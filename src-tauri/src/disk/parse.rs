//! Разбор ответа обхода: `scripts/disk_measure.sh` и `scripts/disk_held_files.sh`.

use crate::disk::{DiskEntry, DiskEntryKind, DiskMeasurement, HeldFile, HeldProcess, UnnamedEntry};
use crate::file_systems::FileSystemKind;
use crate::file_systems::{kind_of, rank, unescape};
use crate::script_output::sections;
use std::collections::HashMap;

/// Сколько записей отдаёт скрипт; ровно столько же значит, что были и другие.
const MOST_ENTRIES: usize = 5000;

/// Измерение из ответа скрипта; `None` — папки нет, или войти в неё нельзя.
/// Записи начинаются с `spelled`, в ответе вместо него стоит `folder`.
pub(super) fn measurement(
    output: &str,
    mark: &str,
    folder: &str,
    spelled: &str,
) -> Option<DiskMeasurement> {
    let parts = sections(output, mark);
    if parts.contains_key("nofolder") {
        return None;
    }
    let lines = |name: &str| {
        parts
            .get(name)
            .into_iter()
            .flatten()
            .copied()
            .filter(|line| !line.is_empty())
    };
    // Чего нет, то остаётся `None` на своём месте: без кода обход не закончен.
    let walk: Vec<Option<u64>> = lines("walk")
        .next()
        .map(|line| line.split(' ').map(|word| word.parse().ok()).collect())
        .unwrap_or_default();
    let said = |at: usize| walk.get(at).copied().flatten();
    let facts: HashMap<&str, Facts> = lines("facts").filter_map(facts).collect();
    let mut entries = Vec::new();
    let mut unnamed: Vec<UnnamedEntry> = Vec::new();
    let mut listed = 0;
    for line in lines("entries") {
        let mut fields = line.splitn(3, '\t');
        let (Some(size), Some(state), Some(path)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (Ok(kilobytes), Some(inside)) = (size.parse::<u64>(), path.strip_prefix(spelled))
        else {
            continue;
        };
        listed += 1;
        let bytes = kilobytes.saturating_mul(1024);
        let path = place(folder, inside);
        if state == "broken" {
            let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
            let entry = UnnamedEntry {
                folder: if parent.is_empty() { "/" } else { parent }.to_string(),
                beginning: path.clone(),
                bytes,
            };
            // Всё, что лежит в такой папке, обрывается на том же месте; сама
            // папка больше своего содержимого и поэтому стоит раньше.
            if !unnamed.iter().any(|one| one.beginning == entry.beginning) {
                unnamed.push(entry);
            }
            continue;
        }
        let known = facts.get(line.splitn(3, '\t').nth(2).unwrap_or_default());
        entries.push(DiskEntry {
            path,
            bytes,
            kind: known.map_or(DiskEntryKind::Other, |facts| facts.kind),
            modified_at: known.map(|facts| facts.modified_at),
            length_bytes: known.map(|facts| facts.length),
        });
    }
    name_folders(&mut entries);
    let place = lines("place").next().and_then(|line| line.split_once('\t'));
    Some(DiskMeasurement {
        folder: folder.to_string(),
        walked: said(1).unwrap_or(0),
        unread: said(2).unwrap_or(0),
        // Код 1 — du не прочитал часть папок, остальное он прошёл.
        cut: said(0).is_none_or(|code| code > 1),
        capped: listed >= MOST_ENTRIES,
        entries,
        unnamed,
        // На btrfs место подключения показывает подтом, но место у них общее.
        whole: place.is_some_and(|(source, kind)| source == "/" || kind == "btrfs"),
        file_system: place.map(|(_, kind)| kind.to_string()),
        used_bytes: lines("used")
            .next()
            .and_then(|line| line.parse::<u64>().ok()?.checked_mul(1024)),
        held: held(&parts),
        gap: None,
    })
}

/// Путь записи без необычного написания папки.
fn place(folder: &str, inside: &str) -> String {
    if inside.is_empty() {
        folder.to_string()
    } else {
        format!("{}{inside}", folder.trim_end_matches('/'))
    }
}

/// Что `stat` сказал о записи.
struct Facts {
    modified_at: i64,
    length: u64,
    kind: DiskEntryKind,
}

/// Строка `stat`: время, длина, вид, путь.
fn facts(line: &str) -> Option<(&str, Facts)> {
    let mut fields = line.splitn(4, '|');
    let modified_at = fields.next()?.parse().ok()?;
    let length = fields.next()?.parse().ok()?;
    let kind = match fields.next()? {
        "directory" => DiskEntryKind::Folder,
        "regular file" => DiskEntryKind::File,
        _ => DiskEntryKind::Other,
    };
    Some((
        fields.next()?,
        Facts {
            modified_at,
            length,
            kind,
        },
    ))
}

/// Запись, внутри которой лежат другие, — папка, даже если `stat` о ней молчит:
/// программы может не быть, а сама папка могла исчезнуть после обхода.
fn name_folders(entries: &mut [DiskEntry]) {
    let parents: Vec<String> = entries
        .iter()
        .filter_map(|entry| Some(entry.path.rsplit_once('/')?.0.to_string()))
        .collect();
    let parents: std::collections::HashSet<&str> = parents.iter().map(String::as_str).collect();
    for entry in entries {
        if parents.contains(entry.path.trim_end_matches('/')) {
            entry.kind = DiskEntryKind::Folder;
        }
    }
}

/// Удалённые файлы, которые держат процессы. Один файл бывает у нескольких
/// процессов и дескрипторов. Файлы в памяти места на диске не занимают.
fn held(parts: &HashMap<&str, Vec<&str>>) -> Vec<HeldFile> {
    let lines = |name: &str| parts.get(name).into_iter().flatten().copied();
    let names: HashMap<&str, &str> = lines("names")
        .filter_map(|line| line.split_once('\t'))
        .collect();
    let mounts = Mounts::read(lines("devices"));
    let mut order: Vec<(&str, &str)> = Vec::new();
    let mut files: HashMap<(&str, &str), HeldFile> = HashMap::new();
    for line in lines("held") {
        let fields: Vec<&str> = line.splitn(7, '\t').collect();
        let [device, inode, blocks, holders, pid, mount, path] = fields.as_slice() else {
            continue;
        };
        let (Ok(number), Ok(blocks), Ok(pid)) = (
            device.parse::<u64>(),
            blocks.parse::<u64>(),
            pid.parse::<u32>(),
        ) else {
            continue;
        };
        let home = mounts.of(number, mount);
        if home.is_some_and(|disk| disk.kind == FileSystemKind::Memory) || in_memory(path) {
            continue;
        }
        let file = files.entry((device, inode)).or_insert_with(|| {
            order.push((device, inode));
            HeldFile {
                path: (*path).to_string(),
                bytes: blocks.saturating_mul(512),
                mounts: Vec::new(),
                processes: Vec::new(),
                holders: holders.parse().unwrap_or(0),
            }
        });
        if let Some(disk) = home.filter(|_| file.mounts.is_empty()) {
            file.mounts = disk.places.iter().map(|(place, _)| place.clone()).collect();
        }
        file.processes.push(HeldProcess {
            pid,
            name: names
                .get(pid.to_string().as_str())
                .map(|name| (*name).to_string())
                .filter(|name| !name.is_empty()),
        });
    }
    order
        .into_iter()
        .filter_map(|key| files.remove(&key))
        .collect()
}

/// Диск, на котором лежит удерживаемый файл.
struct Home {
    kind: FileSystemKind,
    /// Места подключения, главное первым, и подключён ли там корень.
    places: Vec<(String, bool)>,
}

/// Подключения сервера: по номеру подключения и по номеру устройства.
struct Mounts<'a> {
    homes: HashMap<u64, Home>,
    devices: HashMap<&'a str, u64>,
}

impl<'a> Mounts<'a> {
    /// Читает строки части `devices`.
    fn read(lines: impl Iterator<Item = &'a str>) -> Self {
        let mut homes: HashMap<u64, Home> = HashMap::new();
        let mut devices = HashMap::new();
        for line in lines {
            let fields: Vec<&str> = line.split('\t').collect();
            let [id, device, kind, folder, path] = fields.as_slice() else {
                continue;
            };
            let Some(device) = device_number(device) else {
                continue;
            };
            devices.insert(*id, device);
            homes
                .entry(device)
                .or_insert_with(|| Home {
                    kind: kind_of(kind),
                    places: Vec::new(),
                })
                .places
                .push((unescape(path), *folder == "/"));
        }
        for home in homes.values_mut() {
            home.places.sort_by_key(|(path, whole)| rank(path, *whole));
        }
        Self { homes, devices }
    }

    /// Диск файла. Номер устройства надёжнее, но на btrfs он принадлежит подтому,
    /// и тогда диск узнаётся по номеру подключения.
    fn of(&self, device: u64, mount: &str) -> Option<&Home> {
        self.homes
            .get(&device)
            .or_else(|| self.homes.get(self.devices.get(mount)?))
    }
}

/// Файл, которого на диске никогда не было: ядро держит его в памяти и пишет
/// похожим на удалённый.
fn in_memory(path: &str) -> bool {
    [
        "/memfd:",
        "/SYSV",
        "/dev/zero",
        "/dev/shm/",
        "/[aio]",
        "/drm mm object",
        "/i915",
    ]
    .iter()
    .any(|start| path.starts_with(start))
}

/// Номер устройства, каким его называет `stat`, из записи «старший:младший».
fn device_number(text: &str) -> Option<u64> {
    let (major, minor) = text.split_once(':')?;
    let (major, minor) = (major.parse::<u64>().ok()?, minor.parse::<u64>().ok()?);
    Some((minor & 0xff) | (major & 0xfff) << 8 | (minor & !0xff) << 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Измерение папки `/srv` из частей ответа; `~` в нём стоит вместо
    /// необычного написания, `,` — вместо табуляции.
    fn read(parts: &str) -> DiskMeasurement {
        let text = parts.replace('~', "/srv/.//.").replace(',', "\t");
        measurement(&text, "MM", "/srv", "/srv/.//.").expect("the folder is there")
    }

    /// Записи получают настоящие пути, вид и время, а папка узнаётся и тогда,
    /// когда `stat` о ней промолчал.
    #[test]
    fn entries_get_their_real_paths() {
        let found = read(
            "MM walk\n0 12 0\nMM entries\n900,whole,~\n800,whole,~/a  b\n700,whole,~/a  b/file\nMM facts\n17|717000|regular file|~/a  b/file\n5|4096|directory|~\n",
        );
        let shown: Vec<_> = found
            .entries
            .iter()
            .map(|one| (one.path.as_str(), one.bytes / 1024, one.kind))
            .collect();
        assert_eq!(
            shown,
            [
                ("/srv", 900, DiskEntryKind::Folder),
                ("/srv/a  b", 800, DiskEntryKind::Folder),
                ("/srv/a  b/file", 700, DiskEntryKind::File),
            ]
        );
        assert_eq!(found.entries[2].modified_at, Some(17));
        assert_eq!(found.entries[1].modified_at, None);
        assert_eq!((found.walked, found.unread, found.cut), (12, 0, false));
    }

    /// Имя, оборванное на переводе строки, не показано как настоящее, а всё
    /// содержимое такой папки — одна запись.
    #[test]
    fn a_broken_name_is_told_by_its_folder() {
        let found = read(
            "MM walk\n0 3 0\nMM entries\n900,whole,~\n500,broken,~/in/x\n400,broken,~/in/x\n300,broken,~/y\n999,whole,/etc/forged\n",
        );
        assert_eq!(found.entries.len(), 1);
        let shown: Vec<_> = found
            .unnamed
            .iter()
            .map(|one| (one.folder.as_str(), one.bytes / 1024))
            .collect();
        assert_eq!(shown, [("/srv/in", 500), ("/srv", 300)]);
    }

    /// Прерванный обход неполон, непрочитанные папки его не прерывают, а ответ
    /// без итога полным не считается.
    #[test]
    fn an_unfinished_walk_is_told() {
        for (walk, cut) in [
            ("0 3 0", false),
            ("1 3 2", false),
            ("124 3 0", true),
            ("143 3 0", true),
            (" 0 0", true),
            ("", true),
        ] {
            assert_eq!(read(&format!("MM walk\n{walk}\n")).cut, cut, "{walk:?}");
        }
        assert_eq!(read("MM walk\n1 3 2\n").unread, 2);
    }

    /// Сверять с занятым местом можно только всю файловую систему.
    #[test]
    fn only_a_whole_file_system_is_compared() {
        for (place, whole) in [
            ("/,ext4", true),
            ("/@home,btrfs", true),
            ("/var/lib/docker,ext4", false),
            ("", false),
        ] {
            let found = read(&format!("MM place\n{place}\nMM used\n40\n"));
            assert_eq!(found.whole, whole, "{place}");
            assert_eq!(found.used_bytes, Some(40 * 1024));
        }
    }

    /// Корень не теряет и не удваивает черту.
    #[test]
    fn paths_in_the_root_have_one_slash() {
        let text = "MM walk\n0 2 0\nMM entries\n9\twhole\t/.//.\n8\twhole\t/.//./var\n7\tbroken\t/.//./x\n";
        let found = measurement(text, "MM", "/", "/.//.").unwrap();
        let paths: Vec<_> = found.entries.iter().map(|one| one.path.as_str()).collect();
        assert_eq!(paths, ["/", "/var"]);
        assert_eq!(found.entries[0].kind, DiskEntryKind::Folder);
        assert_eq!(found.unnamed[0].folder, "/");
    }

    /// Папки нет — измерения нет.
    #[test]
    fn a_missing_folder_has_no_measurement() {
        assert!(measurement("\nMM nofolder\n\nMM end\n", "MM", "/x", "/x/.").is_none());
    }

    /// Файл у двух процессов считается один раз, а файлы в памяти — ни разу.
    #[test]
    fn a_held_file_is_counted_once() {
        let found = read(
            "MM held\n2049,7,100,30,10,21,/var/log/a,b (old)\n2049,7,100,30,11,21,/var/log/a\n40,3,900,1,10,23,/run/x\n1,5,900,1,12,1,/memfd:wayland\n66306,7,20,1,12,-,/lost\nMM names\n10,nginx\n11,\nMM devices\n20,8:1,ext4,/srv,/srv\n21,8:1,ext4,/,/mnt/storage\n23,0:40,tmpfs,/,/run\n",
        );
        assert_eq!(found.held.len(), 2);
        let log = &found.held[0];
        assert_eq!(log.path, "/var/log/a\tb (old)");
        assert_eq!((log.bytes, log.holders), (51_200, 30));
        // Главное место то же, что и в списке дисков: где подключён корень.
        assert_eq!(log.mounts, ["/mnt/storage", "/srv"]);
        assert_eq!(
            log.processes,
            [
                HeldProcess {
                    pid: 10,
                    name: Some("nginx".to_string())
                },
                HeldProcess {
                    pid: 11,
                    name: None
                }
            ]
        );
        assert!(found.held[1].mounts.is_empty());
    }

    /// На btrfs устройство файла в mountinfo не встречается: диск узнаётся по номеру
    /// подключения. Числа взяты с настоящего btrfs.
    #[test]
    fn a_held_file_on_a_subvolume_has_its_disk() {
        let found = read(
            "MM held\n166,257,100,1,10,401,/b/sub/log\nMM names\nMM devices\n401,0:130,btrfs,/,/b\n633,0:130,btrfs,/sub,/again\n",
        );
        assert_eq!(found.held[0].mounts, ["/b", "/again"]);
    }

    /// Номер устройства складывается так же, как в ядре.
    #[test]
    fn a_device_number_is_the_one_of_stat() {
        assert_eq!(device_number("8:1"), Some(2049));
        assert_eq!(device_number("0:130"), Some(130));
        assert_eq!(device_number("0:300"), Some(1_048_620));
        assert_eq!(device_number("259:1"), Some(66305));
        assert_eq!(device_number("x"), None);
    }
}
