//! Раздел «Файлы»: содержимое каталогов и действия с файлами.
//!
//! Передача файлов — в `file_transfer.rs`, правка текста — в `file_editor.rs`.

use crate::models::*;
use crate::paging::{page, page_limit};
use crate::remote_write::{is_directory, remote_path};
use crate::ssh::{ensure_not_cancelled, quote_shell, with_client};
use crate::storage::Store;
use crate::sudo::execute_privileged;
use ssh2::{ErrorCode, FileStat, RenameFlags};
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};

/// Страница содержимого каталога в порядке, в каком его отдаёт сервер.
pub fn list_files(
    store: &Store,
    server_id: &str,
    request: &RemotePathRequest,
    operation_id: Option<&str>,
) -> Result<Page<RemoteFile>, String> {
    let path = remote_path(&request.path)?;
    with_client(store, server_id, operation_id, |client, _profile| {
        client.check_cancelled()?;
        let sftp = client.sftp()?;
        let mut directory = sftp
            .opendir(&path)
            .map_err(|error| format!("Could not list {}: {error}", path.display()))?;
        let limit = page_limit(request.limit);
        let mut visible_index = 0_usize;
        let mut result = Vec::with_capacity(limit.saturating_add(1));
        loop {
            client.check_cancelled()?;
            let (filename, stat) = match directory.readdir() {
                Ok(entry) => entry,
                // libssh2 сообщает о конце каталога кодом LIBSSH2_ERROR_FILE.
                Err(error) if error.code() == ErrorCode::Session(-16) => break,
                Err(error) => return Err(format!("Could not list {}: {error}", path.display())),
            };
            if filename == Path::new(".") || filename == Path::new("..") {
                continue;
            }
            let Some(name) = filename
                .file_name()
                .map(|value| value.to_string_lossy().to_string())
            else {
                continue;
            };
            let hidden = name.starts_with('.');
            if hidden && !request.show_hidden {
                continue;
            }
            if visible_index < request.offset {
                visible_index += 1;
                continue;
            }
            result.push(remote_file(path.join(filename), stat, hidden));
            visible_index += 1;
            if result.len() > limit {
                break;
            }
        }
        Ok(page(result, limit))
    })
}

/// Действие с файлом или каталогом. Всё, кроме смены владельца, идёт через SFTP с
/// правами пользователя соединения; владелец меняется от root.
pub fn file_action(
    store: &Store,
    server_id: &str,
    action: &str,
    path: &str,
    target: Option<String>,
    mode: Option<String>,
    operation_id: Option<&str>,
) -> Result<(), String> {
    let path = remote_path(path)?;
    if action == "delete" {
        check_deletable(&path)?;
    }
    with_client(store, server_id, operation_id, |client, profile| {
        client.check_cancelled()?;
        let cancellation = client.cancellation_token();
        let sftp = client.sftp()?;
        let result = match action {
            "mkdir" => sftp
                .mkdir(&path, 0o755)
                .map_err(|error| format!("Could not create folder: {error}")),
            "touch" => {
                let _ = sftp
                    .create(&path)
                    .map_err(|error| format!("Could not create file: {error}"))?;
                Ok(())
            }
            "rename" => {
                let target = target
                    .as_deref()
                    .ok_or_else(|| "Choose a new name".to_string())?;
                let destination = path.parent().unwrap_or(Path::new("/")).join(target);
                sftp.rename(&path, &destination, Some(RenameFlags::OVERWRITE))
                    .map_err(|error| format!("Could not rename file: {error}"))
            }
            "delete" => delete_remote(&sftp, &path, cancellation.as_ref()),
            "chmod" => {
                let mode = mode
                    .as_deref()
                    .ok_or_else(|| "Enter a permission mode such as 644".to_string())?;
                // Только права: по прежнему размеру сервер обрезал бы файл, в
                // который сейчас пишут.
                sftp.setstat(
                    &path,
                    FileStat {
                        perm: Some(parse_mode(mode)?),
                        size: None,
                        uid: None,
                        gid: None,
                        atime: None,
                        mtime: None,
                    },
                )
                .map_err(|error| format!("Could not change permissions: {error}"))
            }
            "chown" => {
                let owner = target
                    .as_deref()
                    .ok_or_else(|| "Enter an owner as uid:gid".to_string())?;
                let mut fields = owner.split(':');
                let uid = fields
                    .next()
                    .filter(|value| value.chars().all(|character| character.is_ascii_digit()))
                    .ok_or_else(|| "Owner must use numeric uid:gid values".to_string())?;
                let gid = fields
                    .next()
                    .filter(|value| value.chars().all(|character| character.is_ascii_digit()))
                    .ok_or_else(|| "Owner must use numeric uid:gid values".to_string())?;
                if fields.next().is_some() {
                    return Err("Owner must use uid:gid".to_string());
                }
                execute_privileged(
                    client,
                    profile,
                    store,
                    &format!("chown {uid}:{gid} {}", quote_shell(&path.to_string_lossy())),
                )
                .map(|_| ())
            }
            _ => Err("Unsupported file action".to_string()),
        };
        result?;
        ensure_not_cancelled(cancellation.as_ref())
    })
}

/// Читает права в восьмеричной записи: `644`, `0755`, `000`.
fn parse_mode(text: &str) -> Result<u32, String> {
    let text = text.trim();
    // `from_str_radix` принимает и знак `+`.
    let is_octal = text.bytes().all(|byte| matches!(byte, b'0'..=b'7'));
    u32::from_str_radix(text, 8)
        .ok()
        .filter(|mode| is_octal && *mode <= 0o7777)
        .ok_or_else(|| "Permission mode must be octal, such as 644 or 755".to_string())
}

/// Описание записи каталога по её свойствам.
fn remote_file(path: PathBuf, stat: FileStat, hidden: bool) -> RemoteFile {
    let kind = match stat.perm.unwrap_or(0) & 0o170000 {
        0o040000 => "directory",
        0o120000 => "symlink",
        _ => "file",
    };
    RemoteFile {
        name: path
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string()),
        path: path.to_string_lossy().to_string(),
        kind: kind.to_string(),
        size_bytes: stat.size.unwrap_or(0),
        modified_at: stat.mtime.map(|value| value as i64),
        permissions: stat.perm.map(permissions_string),
        uid: stat.uid,
        gid: stat.gid,
        hidden,
    }
}

/// Права в записи `rwxr-xr-x`.
fn permissions_string(value: u32) -> String {
    let chars = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    chars
        .iter()
        .map(|(bit, character)| if value & bit != 0 { *character } else { '-' })
        .collect()
}

/// Проверяет, что путь можно отдавать на удаление. Проверка стоит в бэкенде,
/// хотя интерфейс таких путей не отправляет: удаление рекурсивное и
/// необратимое.
///
/// Отклоняется корень `/` и путь с косой чертой в конце. С такой чертой
/// `lstat` проходит сквозь символическую ссылку, и вместо ссылки стёрлось бы
/// содержимое каталога, на который она ведёт.
fn check_deletable(path: &Path) -> Result<(), String> {
    let named = path
        .components()
        .any(|component| matches!(component, std::path::Component::Normal(_)));
    if !named {
        return Err("The root folder of the server cannot be deleted".to_string());
    }
    if path.to_string_lossy().ends_with('/') {
        return Err(format!(
            "The path to delete must not end with a slash: {}",
            path.display()
        ));
    }
    Ok(())
}

/// Удаляет файл или каталог со всем содержимым через SFTP.
///
/// Путь проверяется через `lstat`: символическая ссылка удаляется сама, а то,
/// на что она ведёт, остаётся. Путь должен пройти `check_deletable`. Удаление не атомарно: отмена или ошибка
/// оставляют каталог удалённым наполовину.
fn delete_remote(
    sftp: &ssh2::Sftp,
    path: &Path,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<(), String> {
    ensure_not_cancelled(cancellation)?;
    let stat = sftp
        .lstat(path)
        .map_err(|error| format!("Could not inspect remote path: {error}"))?;
    if is_directory(stat.perm) {
        for (child, _) in sftp
            .readdir(path)
            .map_err(|error| format!("Could not read remote folder: {error}"))?
        {
            ensure_not_cancelled(cancellation)?;
            delete_remote(sftp, &path.join(child), cancellation)?;
        }
        sftp.rmdir(path)
            .map_err(|error| format!("Could not delete remote folder: {error}"))
    } else {
        sftp.unlink(path)
            .map_err(|error| format!("Could not delete remote file: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Косая черта в конце провела бы удаление сквозь ссылку.
    #[test]
    fn a_path_ending_with_a_slash_is_never_deleted() {
        assert!(check_deletable(Path::new("/srv/link/")).is_err());
        assert!(check_deletable(Path::new("/srv/link//")).is_err());
    }

    /// Корень удалить нельзя, как бы он ни был записан.
    #[test]
    fn the_root_folder_is_never_deleted() {
        assert!(check_deletable(Path::new("/")).is_err());
        assert!(check_deletable(Path::new("//")).is_err());
        assert!(check_deletable(Path::new("/srv")).is_ok());
        assert!(check_deletable(Path::new("/srv/data ")).is_ok());
    }

    /// Вид записи и права берутся из режима файла.
    #[test]
    fn a_remote_file_is_described_by_its_mode() {
        for (perm, kind, permissions) in [
            (0o100644, "file", "rw-r--r--"),
            (0o040755, "directory", "rwxr-xr-x"),
            (0o120777, "symlink", "rwxrwxrwx"),
            (0o100000, "file", "---------"),
        ] {
            let stat = FileStat {
                size: Some(5),
                uid: Some(1000),
                gid: Some(100),
                perm: Some(perm),
                atime: None,
                mtime: Some(7),
            };
            let file = remote_file(PathBuf::from("/srv/.my file"), stat, true);
            assert_eq!(
                (file.name.as_str(), file.path.as_str()),
                (".my file", "/srv/.my file")
            );
            assert_eq!(
                (file.kind.as_str(), file.permissions.as_deref()),
                (kind, Some(permissions))
            );
            assert_eq!((file.size_bytes, file.modified_at), (5, Some(7)));
            assert_eq!(
                (file.uid, file.gid, file.hidden),
                (Some(1000), Some(100), true)
            );
        }
    }

    /// Права читаются как восьмеричное число, включая полный запрет.
    #[test]
    fn permission_modes_are_octal() {
        for (text, mode) in [
            ("644", 0o644),
            (" 0755 ", 0o755),
            ("000", 0),
            ("0", 0),
            ("7777", 0o7777),
        ] {
            assert_eq!(parse_mode(text), Ok(mode), "{text}");
        }
        for text in ["", " ", "89", "abc", "10000", "-644", "+644", "6 4 4"] {
            assert!(parse_mode(text).is_err(), "{text}");
        }
    }
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::{connect, sh, workspace};
    use crate::ssh::live_tests::Live;
    use crate::ssh::SshClient;

    /// Удаление каталога с пробелом на конце имени не трогает соседний каталог
    /// без пробела (пункт 1.7 аудита).
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_deleting_a_name_with_a_trailing_space_spares_its_neighbour() {
        let mut client = connect();
        let dir = workspace(&mut client, "delete-exact");
        sh(
            &mut client,
            &format!("mkdir '{dir}/data' '{dir}/data ' && echo keep > '{dir}/data/a' && echo drop > '{dir}/data /a'"),
        );
        let path = remote_path(&format!("{dir}/data ")).unwrap();
        check_deletable(&path).unwrap();
        let sftp = client.sftp().unwrap();
        delete_remote(&sftp, &path, None).unwrap();
        drop(sftp);
        assert_eq!(sh(&mut client, &format!("ls -A '{dir}' | wc -l")), "1");
        assert_eq!(sh(&mut client, &format!("cat '{dir}/data/a'")), "keep");
        assert_eq!(
            sh(
                &mut client,
                &format!("test -e '{dir}/data ' && echo there || echo gone")
            ),
            "gone"
        );
    }

    /// Удаление ссылки на каталог убирает только саму ссылку, а её путь с
    /// косой чертой в конце отклоняется.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_deleting_a_link_spares_the_folder_it_points_to() {
        let mut client = connect();
        let dir = workspace(&mut client, "delete-link");
        sh(
            &mut client,
            &format!("mkdir '{dir}/target' && echo keep > '{dir}/target/a' && ln -s '{dir}/target' '{dir}/link'"),
        );
        assert!(check_deletable(&remote_path(&format!("{dir}/link/")).unwrap()).is_err());
        let path = remote_path(&format!("{dir}/link")).unwrap();
        check_deletable(&path).unwrap();
        let sftp = client.sftp().unwrap();
        delete_remote(&sftp, &path, None).unwrap();
        drop(sftp);
        assert_eq!(sh(&mut client, &format!("ls -A '{dir}'")), "target");
        assert_eq!(sh(&mut client, &format!("cat '{dir}/target/a'")), "keep");
    }

    /// Смена прав не трогает содержимое: файл, в который пишут, не теряет строк,
    /// а права каталога меняются без ошибки.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_changing_permissions_touches_nothing_else() {
        let mut client = connect();
        let dir = workspace(&mut client, "chmod");
        let live = Live::new();
        let server = live.trusted_server(2221);
        let chmod = |name: &str, mode: &str| {
            let path = format!("{dir}/{name}");
            let mode = Some(mode.to_string());
            file_action(&live.store, &server.id, "chmod", &path, None, mode, None)
        };
        let mode_of =
            |client: &mut SshClient, name: &str| sh(client, &format!("stat -c %a '{dir}/{name}'"));
        sh(
            &mut client,
            &format!("mkdir '{dir}/folder' && echo old > '{dir}/quiet' && touch -d '2020-01-01 00:00:00' '{dir}/quiet'"),
        );
        assert_eq!(chmod("folder", "700"), Ok(()));
        assert_eq!(mode_of(&mut client, "folder"), "700");
        assert!(chmod("quiet", "89").is_err());
        assert_eq!(chmod("quiet", "000"), Ok(()));
        assert_eq!(mode_of(&mut client, "quiet"), "0");
        assert!(sh(&mut client, &format!("stat -c %y '{dir}/quiet'")).starts_with("2020-01-01"));

        sh(
            &mut client,
            &format!("touch '{dir}/run'; (i=0; while [ -e '{dir}/run' ]; do i=$((i+1)); echo $i; done >> '{dir}/log') >/dev/null 2>&1 & sleep 0.3"),
        );
        for _ in 0..10 {
            assert_eq!(chmod("log", "640"), Ok(()));
        }
        sh(&mut client, &format!("rm '{dir}/run'; sleep 0.3"));
        let gaps = format!(
            "awk '$1 != last + 1 {{ n++ }} {{ last = $1 }} END {{ print n + 0 }}' '{dir}/log'"
        );
        assert_eq!(sh(&mut client, &gaps), "0", "lines were lost");
    }

    /// Файлы: скрытые показываются по запросу, страницы не пересекаются,
    /// каталог создаётся и удаляется.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_files_are_listed_created_and_deleted() {
        let mut client = connect();
        let dir = workspace(&mut client, "browse");
        sh(
            &mut client,
            &format!("cd '{dir}' && echo 12345 > a && ln -s a link && : > .hidden"),
        );
        let live = Live::new();
        let id = live.trusted_server(2221).id;
        let list = |hidden: bool, offset: usize, limit: usize| {
            let request: RemotePathRequest = serde_json::from_value(serde_json::json!({
                "path": dir, "showHidden": hidden, "offset": offset, "limit": limit,
            }))
            .unwrap();
            let page = list_files(&live.store, &id, &request, None).unwrap();
            let names = page
                .items
                .iter()
                .map(|file| (file.name.clone(), file.kind.clone()));
            (names.collect::<Vec<_>>(), page.has_more)
        };
        let act = |action: &str, name: &str, target: Option<&str>| {
            let path = format!("{dir}/{name}");
            let target = target.map(str::to_string);
            file_action(&live.store, &id, action, &path, target, None, None)
        };
        assert_eq!(act("mkdir", "folder", None), Ok(()));
        let (mut names, has_more) = list(false, 0, 50);
        names.sort();
        let entry = |name: &str, kind: &str| (name.to_string(), kind.to_string());
        assert_eq!(
            names,
            [
                entry("a", "file"),
                entry("folder", "directory"),
                entry("link", "symlink")
            ]
        );
        assert!(!has_more);
        assert_eq!(list(true, 0, 50).0.len(), 4);
        let (mut pages, has_more) = list(false, 0, 2);
        assert!(has_more);
        pages.extend(list(false, 2, 2).0);
        pages.sort();
        assert_eq!(pages, names);

        assert_eq!(act("chown", "a", Some("1:1")), Ok(()));
        assert!(act("chown", "a", Some("root")).is_err());
        assert_eq!(sh(&mut client, &format!("stat -c %u:%g '{dir}/a'")), "1:1");
        assert_eq!(act("delete", "folder", None), Ok(()));
        assert!(act("nothing", "a", None).is_err());
        assert_eq!(list(false, 0, 50).0.len(), 2);
    }
}
