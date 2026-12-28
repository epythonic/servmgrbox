//! Файловые системы сервера: общий слой «Обзора» и «Места на диске».
//!
//! Сервер называет каждое место подключения отдельно, а место на диске у них
//! общее, поэтому здесь они сложены по устройству: один диск — одна строка.
//! Слоёв контейнеров и служебных систем ядра в ответе скрипта уже нет.

use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Файловая система сервера: одна запись, сколько бы раз она ни была подключена.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSystem {
    /// Главное место подключения.
    pub mount: String,
    /// Остальные папки, где она подключена.
    pub other_mounts: Vec<String>,
    /// Устройство, папка на другом сервере или другое имя источника.
    pub source: String,
    /// Вид, как его называет ядро: `ext4`, `btrfs`, `nfs4`.
    pub file_system: String,
    pub kind: FileSystemKind,
    /// `None` — сервер размера не сообщил.
    pub space: Option<SpaceUsage>,
    /// `None` — файловая система inode не считает.
    pub inodes: Option<InodeUsage>,
    /// Не ответила в срок.
    pub silent: bool,
}

/// Где лежат данные файловой системы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileSystemKind {
    Disk,
    /// На другом сервере: чтение идёт через сеть и может не закончиться.
    Network,
    /// В оперативной памяти.
    Memory,
}

/// Место на файловой системе.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceUsage {
    pub total_bytes: u64,
    pub used_bytes: u64,
    /// Доступно обычному пользователю.
    pub available_bytes: u64,
    /// Оставлено для root и служебных данных: размер минус занятое и доступное.
    pub reserved_bytes: u64,
    /// Доля занятого, как в `df`: без оставленного для root.
    pub percent: f64,
}

/// Число файлов, которое файловая система ещё может создать.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InodeUsage {
    pub total: u64,
    pub used: u64,
    pub percent: f64,
}

/// Скрипт чтения; его же проверяют сценарии в `scripts/access/`.
const SCRIPT: &str = include_str!("scripts/file_systems.sh");

/// Скрипт для дописывания к скрипту раздела. `patience` — сколько секунд ждать
/// одну сетевую файловую систему; все вместе ждут вдвое дольше. С `disks_only` в
/// ответе нет файловых систем в памяти и inode.
pub(crate) fn script(patience: u8, disks_only: bool) -> String {
    let disks_only = if disks_only { "yes" } else { "" };
    format!("patience={patience}\ndisks_only={disks_only}\n{SCRIPT}")
}

/// Насколько место подключения представляет свою файловую систему: чем меньше,
/// тем лучше. `whole` — подключён её корень, а не папка внутри неё.
pub(crate) fn rank(path: &str, whole: bool) -> (bool, bool, usize) {
    (path != "/", !whole, path.chars().count())
}

/// Место подключения из ответа скрипта.
struct Place {
    path: String,
    source: String,
    kind: String,
    /// Подключён корень файловой системы, а не папка внутри неё.
    whole: bool,
    /// Подключён отдельный файл: так контейнеру дают `/etc/hosts`.
    file: bool,
}

impl Place {
    /// Чем меньше, тем лучше место представляет свою файловую систему.
    fn order(&self) -> (bool, (bool, bool, usize)) {
        (self.file, rank(&self.path, self.whole))
    }
}

/// Разбирает ответ скрипта. Готовые образы (snap, ISO) всегда заняты целиком и
/// диском не считаются, если только с образа не запущен сам сервер.
pub(crate) fn parse(lines: &[&str]) -> Vec<FileSystem> {
    let mut order = Vec::new();
    let mut places: HashMap<&str, Vec<Place>> = HashMap::new();
    let mut spaces = HashMap::new();
    let mut inodes = HashMap::new();
    let mut silent = HashSet::new();
    for line in lines {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["mount", device, kind, source, folder, path, shape] => {
                if !places.contains_key(device) {
                    order.push(*device);
                }
                places.entry(device).or_default().push(Place {
                    path: unescape(path),
                    source: unescape(source),
                    kind: (*kind).to_string(),
                    whole: *folder == "/",
                    file: *shape == "file",
                });
            }
            ["space", device, total, used, available] => {
                if let Some(space) = space(total, used, available) {
                    spaces.insert(*device, space);
                }
            }
            ["inodes", device, total, used] => {
                if let Some(usage) = inode_usage(total, used) {
                    inodes.insert(*device, usage);
                }
            }
            ["silent", device] => {
                silent.insert(*device);
            }
            _ => {}
        }
    }
    order
        .into_iter()
        .filter_map(|device| {
            let mut places = places.remove(device)?;
            places.sort_by_key(Place::order);
            let mut places = places.into_iter();
            let main = places.next()?;
            // От этой файловой системы видны только отдельные файлы: так контейнеру
            // дают `/etc/hosts`, диска за ними он не видит.
            if main.file {
                return None;
            }
            if main.path != "/" && is_image(&main.kind) {
                return None;
            }
            let space = spaces.remove(device);
            let silent = silent.contains(device);
            // Служебная система без размера, которой нет в списке скрипта.
            if space.is_none() && !silent && kind_of(&main.kind) != FileSystemKind::Network {
                return None;
            }
            Some(FileSystem {
                kind: kind_of(&main.kind),
                mount: main.path,
                other_mounts: places
                    .filter(|place| !place.file)
                    .map(|place| place.path)
                    .collect(),
                source: main.source,
                file_system: main.kind,
                space,
                inodes: inodes.remove(device),
                silent,
            })
        })
        .collect()
}

/// Готовый образ только для чтения.
fn is_image(kind: &str) -> bool {
    matches!(
        kind,
        "squashfs"
            | "erofs"
            | "cramfs"
            | "iso9660"
            | "udf"
            | "fuse.snapfuse"
            | "fuse.squashfuse"
            | "fuse.squashfuse_ll"
    )
}

/// Где лежат данные файловой системы этого вида.
pub(crate) fn kind_of(kind: &str) -> FileSystemKind {
    match kind {
        "tmpfs" | "ramfs" | "zram" => FileSystemKind::Memory,
        "nfs" | "nfs4" | "cifs" | "smb3" | "smbfs" | "ceph" | "glusterfs" | "9p" | "afs"
        | "lustre" | "beegfs" | "virtiofs" | "fuse" => FileSystemKind::Network,
        _ if kind.starts_with("fuse.") => FileSystemKind::Network,
        _ => FileSystemKind::Disk,
    }
}

/// Место из чисел `df`, килобайт. Файловая система без размера его не имеет.
/// Доля считается как в `df`: от того, что достанется обычному пользователю.
fn space(total: &str, used: &str, available: &str) -> Option<SpaceUsage> {
    let bytes = |value: &str| value.parse::<u64>().ok()?.checked_mul(1024);
    let (total, used, available) = (bytes(total)?, bytes(used)?, bytes(available)?);
    if total == 0 {
        return None;
    }
    let reachable = used.saturating_add(available);
    Some(SpaceUsage {
        total_bytes: total,
        used_bytes: used,
        available_bytes: available,
        reserved_bytes: total.saturating_sub(reachable),
        percent: share(used, reachable),
    })
}

/// Число inode; `None`, если файловая система их не считает, как btrfs.
fn inode_usage(total: &str, used: &str) -> Option<InodeUsage> {
    let (total, used) = (total.parse().ok()?, used.parse().ok()?);
    (total > 0).then(|| InodeUsage {
        total,
        used,
        percent: share(used, total),
    })
}

/// Доля в процентах; от пустого целого — ноль.
fn share(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64 * 100.0
    }
}

/// Путь из записи ядра: пробел, табуляция, перевод строки и обратная черта
/// стоят в ней тремя восьмеричными цифрами после черты.
pub(crate) fn unescape(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('\\') {
        text.push_str(&rest[..at]);
        let code = rest
            .get(at + 1..at + 4)
            .and_then(|digits| u8::from_str_radix(digits, 8).ok())
            .filter(u8::is_ascii);
        match code {
            Some(code) => {
                text.push(char::from(code));
                rest = &rest[at + 4..];
            }
            None => {
                text.push('\\');
                rest = &rest[at + 1..];
            }
        }
    }
    text.push_str(rest);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Строки ответа: поля разделены запятыми, чтобы их было видно.
    fn read(answer: &[&str]) -> Vec<FileSystem> {
        let lines: Vec<String> = answer.iter().map(|line| line.replace(',', "\t")).collect();
        parse(&lines.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// Диск, подключённый в нескольких местах, — одна строка. Главным местом
    /// считается корень, а отдельные файлы местами не считаются: система, от которой
    /// видны только они, не показана.
    #[test]
    fn a_disk_is_told_once_with_all_its_places() {
        let found = read(&[
            "mount,8:1,ext4,/dev/sda1,/etc/hosts,/etc/hosts,file",
            "mount,8:1,ext4,/dev/sda1,/docker,/var/lib/docker,",
            "mount,8:1,ext4,/dev/sda1,/,/mnt/my\\040disk,",
            "mount,8:2,xfs,/dev/sdb1,/home,/home,",
            "mount,8:2,xfs,/dev/sdb1,/@,/,",
            "mount,8:3,ext4,/dev/sdc1,/run/hosts,/etc/hosts,file",
            "space,8:3,10,1,9",
            "space,8:1,1000,250,700",
            "space,8:2,10,1,9",
        ]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].mount, "/mnt/my disk");
        assert_eq!(found[0].other_mounts, ["/var/lib/docker"]);
        assert_eq!(
            (found[1].mount.as_str(), found[1].other_mounts.as_slice()),
            ("/", ["/home".to_string()].as_slice())
        );
        assert_eq!(found[1].kind, FileSystemKind::Disk);
    }

    /// Доля считается от доступного пользователю, а оставленное root названо
    /// отдельно: размер диска сходится.
    #[test]
    fn the_part_kept_for_root_is_named() {
        let found = read(&["mount,8:1,ext4,/dev/sda1,/,/,", "space,8:1,1000,760,190"]);
        let space = found[0].space.clone().unwrap();
        assert_eq!(space.reserved_bytes, 50 * 1024);
        assert_eq!(space.percent, 80.0);
        assert_eq!(
            space.total_bytes,
            space.used_bytes + space.available_bytes + space.reserved_bytes
        );
    }

    /// btrfs inode не считает: это «неизвестно», а не ноль.
    #[test]
    fn inodes_that_are_not_counted_are_unknown() {
        let found = read(&[
            "mount,0:30,btrfs,/dev/sda1,/@,/,",
            "mount,8:2,ext4,/dev/sdb1,/,/data,",
            "space,0:30,1000,1,900",
            "space,8:2,1000,1,900",
            "inodes,0:30,0,0",
            "inodes,8:2,200,190",
        ]);
        assert_eq!(found[0].inodes, None);
        assert_eq!(found[1].inodes.as_ref().unwrap().percent, 95.0);
    }

    /// Молчащая сетевая система остаётся в списке без чисел, а та, что
    /// отказала сразу, молчащей не названа.
    #[test]
    fn a_silent_file_system_has_no_numbers() {
        let found = read(&[
            "mount,0:60,nfs4,files:/srv,/,/mnt/dead,",
            "mount,0:61,fuse.sshfs,me@there:/,/,/mnt/closed,",
            "silent,0:60",
        ]);
        assert_eq!(found.len(), 2);
        assert!(found[0].silent && found[0].space.is_none());
        assert!(!found[1].silent && found[1].space.is_none());
        assert!(found.iter().all(|one| one.kind == FileSystemKind::Network));
    }

    /// Готовые образы и неизвестные системы без размера — не диски, но корень
    /// остаётся всегда.
    #[test]
    fn images_are_not_disks() {
        let found = read(&[
            "mount,7:0,squashfs,/dev/loop0,/,/,",
            "mount,7:1,squashfs,/dev/loop1,/,/snap/core/1,",
            "mount,11:0,iso9660,/dev/sr0,/,/media/my\\040disc,",
            "mount,0:9,newkernfs,none,/,/run/new,",
            "mount,0:10,tmpfs,tmpfs,/,/run,",
            "space,7:0,900,900,0",
            "space,7:1,900,900,0",
            "space,11:0,900,900,0",
            "space,0:9,0,0,0",
            "space,0:10,100,1,99",
        ]);
        let shown: Vec<_> = found
            .iter()
            .map(|one| (one.mount.as_str(), one.kind))
            .collect();
        assert_eq!(
            shown,
            [
                ("/", FileSystemKind::Disk),
                ("/run", FileSystemKind::Memory)
            ]
        );
    }

    /// Коды ядра читаются один раз: черта, за которой в самом имени стоят
    /// цифры, пробелом не становится.
    #[test]
    fn paths_of_the_kernel_are_read_once() {
        assert_eq!(unescape("/a\\040b\\011c"), "/a b\tc");
        assert_eq!(unescape("/a\\134040b"), "/a\\040b");
        assert_eq!(unescape("/имя\\"), "/имя\\");
        assert_eq!(unescape("/a\\9zя"), "/a\\9zя");
    }
}
