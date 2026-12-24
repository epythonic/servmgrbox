//! Раздел «Файлы»: содержимое каталогов и действия с файлами.
//!
//! Передача файлов — в `file_transfer.rs`, правка текста — в `file_editor.rs`.

use crate::file_failure::{FileFailure, FileReason};
use crate::models::*;
use crate::paging::{page, page_limit};
use crate::remote_write::{is_directory, read_remote_bytes, remote_path};
use crate::ssh::{ensure_not_cancelled, quote_shell, with_client};
use crate::storage::Store;
use crate::sudo::execute_privileged;
use ssh2::{ErrorCode, FileStat, OpenFlags, OpenType, RenameFlags};
use std::cmp::Ordering;
use std::collections::HashMap;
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
            "delete" => delete_remote(&sftp, &path, cancellation.as_ref()).map_err(|failure| {
                if failure.reason == FileReason::Cancelled {
                    crate::ssh::OPERATION_CANCELLED.to_string()
                } else {
                    format!("Could not delete {}: {}", failure.path, failure.detail)
                }
            }),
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
/// на что она ведёт, остаётся. Путь должен пройти `check_deletable`. Удаление
/// не атомарно: отмена или ошибка оставляют каталог удалённым наполовину.
/// Отказ называет запись, на которой удаление остановилось.
fn delete_remote(
    sftp: &ssh2::Sftp,
    path: &Path,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<(), FileFailure> {
    ensure_not_cancelled(cancellation).map_err(|error| FileFailure::from_error(error, path))?;
    let failed = |error: ssh2::Error| FileFailure::from_sftp(&error, path);
    let stat = sftp.lstat(path).map_err(failed)?;
    if is_directory(stat.perm) {
        for (child, _) in sftp.readdir(path).map_err(failed)? {
            delete_remote(sftp, &path.join(child), cancellation)?;
        }
        sftp.rmdir(path).map_err(failed)
    } else {
        sftp.unlink(path).map_err(failed)
    }
}

/// Больше записей из одной папки не читается: дальше список помечается
/// неполным.
const FOLDER_READ_LIMIT: usize = 50_000;
/// Предел размера `/etc/passwd` и `/etc/group` при чтении имён.
const NAMES_LIMIT_BYTES: usize = 1024 * 1024;

/// Вид записи по режиму из ответа SFTP. Запись без режима считается файлом:
/// так её хотя бы можно попробовать открыть.
fn entry_kind(perm: Option<u32>) -> EntryKind {
    match perm.map(|value| value & 0o170000) {
        Some(0o040000) => EntryKind::Directory,
        Some(0o120000) => EntryKind::Symlink,
        Some(0o100000) | None => EntryKind::File,
        Some(_) => EntryKind::Other,
    }
}

/// Запись папки по её свойствам. Имена владельцев и цель ссылки добавляются
/// позже и только записям отдаваемой страницы.
fn folder_entry(folder: &Path, filename: &Path, stat: &FileStat) -> Option<FolderEntry> {
    let name = filename.file_name()?.to_string_lossy().to_string();
    let kind = entry_kind(stat.perm);
    Some(FolderEntry {
        path: folder.join(filename).to_string_lossy().to_string(),
        hidden: name.starts_with('.'),
        name,
        kind,
        // Размер папки — служебное число файловой системы, а не её объём.
        size_bytes: stat.size.filter(|_| kind != EntryKind::Directory),
        modified_at: stat.mtime.map(|value| value as i64),
        mode: stat.perm.map(|value| value & 0o7777),
        uid: stat.uid,
        gid: stat.gid,
        owner: None,
        group: None,
        link: None,
    })
}

/// Сравнивает имена без учёта регистра; при равенстве — как есть, чтобы
/// порядок не менялся между страницами.
fn compare_names(left: &FolderEntry, right: &FolderEntry) -> Ordering {
    left.name
        .to_lowercase()
        .cmp(&right.name.to_lowercase())
        .then_with(|| left.name.cmp(&right.name))
}

/// Что из прочитанной папки показать: отбор, порядок и страница.
struct Arranged {
    items: Vec<FolderEntry>,
    has_more: bool,
    total: usize,
    hidden_count: usize,
}

/// Отбирает записи по показу скрытых и поиску, упорядочивает и вырезает
/// страницу. Папки всегда идут первыми; направление порядка их не
/// переставляет. Запись без размера или времени стоит после записей с ними.
fn arrange(mut entries: Vec<FolderEntry>, request: &FolderRequest) -> Arranged {
    let hidden_count = entries.iter().filter(|entry| entry.hidden).count();
    let needle = request.filter.to_lowercase();
    entries.retain(|entry| {
        (request.show_hidden || !entry.hidden)
            && (needle.is_empty() || entry.name.to_lowercase().contains(&needle))
    });
    let by_column = |left: &FolderEntry, right: &FolderEntry| -> Ordering {
        /// Сравнивает необязательные значения: отсутствующее всегда в конце.
        fn optional<T: Ord>(left: Option<T>, right: Option<T>, descending: bool) -> Ordering {
            match (left, right) {
                (Some(left), Some(right)) if descending => right.cmp(&left),
                (Some(left), Some(right)) => left.cmp(&right),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
        }
        match request.sort {
            FolderSort::Name if request.descending => compare_names(right, left),
            FolderSort::Name => compare_names(left, right),
            FolderSort::Size => optional(left.size_bytes, right.size_bytes, request.descending)
                .then_with(|| compare_names(left, right)),
            FolderSort::Modified => {
                optional(left.modified_at, right.modified_at, request.descending)
                    .then_with(|| compare_names(left, right))
            }
        }
    };
    entries.sort_by(|left, right| {
        let folder = |entry: &FolderEntry| entry.kind != EntryKind::Directory;
        folder(left)
            .cmp(&folder(right))
            .then_with(|| by_column(left, right))
    });
    let total = entries.len();
    let limit = page_limit(request.limit);
    let items: Vec<FolderEntry> = entries
        .into_iter()
        .skip(request.offset)
        .take(limit)
        .collect();
    Arranged {
        has_more: request.offset.saturating_add(items.len()) < total,
        items,
        total,
        hidden_count,
    }
}

/// Имена по номерам из `/etc/passwd` или `/etc/group`: первое поле — имя,
/// третье — номер. Строки, которые так не читаются, пропускаются; при
/// повторе номера остаётся первое имя, как у `ls`.
fn parse_names(text: &str) -> HashMap<u32, String> {
    let mut names = HashMap::new();
    for line in text.lines() {
        let mut fields = line.split(':');
        let (Some(name), Some(_), Some(id)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        let Ok(id) = id.parse::<u32>() else { continue };
        if !name.is_empty() && !name.starts_with('#') {
            names.entry(id).or_insert_with(|| name.to_string());
        }
    }
    names
}

/// Читает имена по номерам из файла сервера. Любая неудача — пустой список:
/// владельцы тогда показаны числами, а список папки всё равно отдаётся.
fn read_names(
    sftp: &ssh2::Sftp,
    file: &str,
    cancellation: Option<&Arc<AtomicBool>>,
) -> HashMap<u32, String> {
    read_remote_bytes(sftp, Path::new(file), NAMES_LIMIT_BYTES, cancellation)
        .map(|bytes| parse_names(&String::from_utf8_lossy(&bytes)))
        .unwrap_or_default()
}

/// Куда ведёт ссылка и что там лежит. Нечитаемая ссылка считается оборванной.
fn link_target(sftp: &ssh2::Sftp, path: &Path) -> LinkTarget {
    let target = sftp
        .readlink(path)
        .map(|target| target.to_string_lossy().to_string())
        .unwrap_or_default();
    let end = match sftp.stat(path) {
        Ok(stat) if is_directory(stat.perm) => LinkEnd::Directory,
        Ok(_) => LinkEnd::File,
        Err(_) => LinkEnd::Broken,
    };
    LinkTarget { target, end }
}

/// Отказ в чтении папки. Ответ сервера уточняется: если путь есть и это не
/// папка, причина так и названа.
fn listing_failure(sftp: &ssh2::Sftp, path: &Path, error: &ssh2::Error) -> String {
    let mut failure = FileFailure::from_sftp(error, path);
    // OpenSSH отвечает на файл вместо папки «нет такого файла».
    if matches!(failure.reason, FileReason::Other | FileReason::NotFound)
        && sftp.stat(path).is_ok_and(|stat| !is_directory(stat.perm))
    {
        failure.reason = FileReason::NotDirectory;
    }
    failure.into_error()
}

/// Страница папки в запрошенном порядке со счётом по всей папке.
///
/// Папка читается целиком на каждую страницу: только так порядок и поиск
/// охватывают её всю. Ничего на сервере не меняет и не запускает команд:
/// только SFTP с правами пользователя соединения.
pub fn list_folder(
    store: &Store,
    server_id: &str,
    request: &FolderRequest,
    operation_id: Option<&str>,
) -> Result<FolderPage, String> {
    let path = remote_path(&request.path)?;
    with_client(store, server_id, operation_id, |client, _profile| {
        client.check_cancelled()?;
        let cancellation = client.cancellation_token();
        let sftp = client.sftp()?;
        let mut directory = sftp
            .opendir(&path)
            .map_err(|error| listing_failure(&sftp, &path, &error))?;
        let mut entries = Vec::new();
        let mut truncated = false;
        loop {
            client.check_cancelled()?;
            let (filename, stat) = match directory.readdir() {
                Ok(entry) => entry,
                // libssh2 сообщает о конце каталога кодом LIBSSH2_ERROR_FILE.
                Err(error) if error.code() == ErrorCode::Session(-16) => break,
                Err(error) => return Err(FileFailure::from_sftp(&error, &path).into_error()),
            };
            if filename == Path::new(".") || filename == Path::new("..") {
                continue;
            }
            if entries.len() == FOLDER_READ_LIMIT {
                truncated = true;
                break;
            }
            entries.extend(folder_entry(&path, &filename, &stat));
        }
        let mut arranged = arrange(entries, request);
        if !arranged.items.is_empty() {
            let users = read_names(&sftp, "/etc/passwd", cancellation.as_ref());
            let groups = read_names(&sftp, "/etc/group", cancellation.as_ref());
            for entry in &mut arranged.items {
                entry.owner = entry.uid.and_then(|uid| users.get(&uid).cloned());
                entry.group = entry.gid.and_then(|gid| groups.get(&gid).cloned());
                if entry.kind == EntryKind::Symlink {
                    client.check_cancelled()?;
                    entry.link = Some(link_target(&sftp, Path::new(&entry.path)));
                }
            }
        }
        Ok(FolderPage {
            items: arranged.items,
            has_more: arranged.has_more,
            total: arranged.total,
            hidden_count: arranged.hidden_count,
            truncated,
        })
    })
}

/// Проверяет имя новой записи: оно называет одну запись в своей папке и
/// ничего больше. Пробелы на краях — часть имени и не обрезаются.
fn check_name(name: &str, folder: &Path) -> Result<(), FileFailure> {
    let valid = !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\0');
    if valid {
        Ok(())
    } else {
        Err(FileFailure::with_detail(
            FileReason::InvalidName,
            folder,
            name,
        ))
    }
}

/// Делит путь новой записи на папку и имя и проверяет имя.
fn new_entry(path: &Path) -> Result<(), FileFailure> {
    let invalid = || FileFailure::new(FileReason::InvalidName, path);
    let text = path.to_string_lossy();
    // Имя берётся из строки, а не через `file_name`: тот молча отбросил бы
    // косую черту в конце.
    let (folder, name) = text.rsplit_once('/').ok_or_else(invalid)?;
    check_name(name, Path::new(folder)).map_err(|_| invalid())
}

/// Занят ли путь: файлом, папкой или ссылкой, пусть и оборванной.
fn is_taken(sftp: &ssh2::Sftp, path: &Path) -> bool {
    sftp.lstat(path).is_ok()
}

/// Отказ в создании или переименовании. Сервер отвечает на занятое имя общим
/// отказом, поэтому занятость проверяется здесь ещё раз, уже после неудачи.
fn creation_failure(sftp: &ssh2::Sftp, path: &Path, error: &ssh2::Error) -> String {
    if is_taken(sftp, path) {
        return FileFailure::new(FileReason::Exists, path).into_error();
    }
    FileFailure::from_sftp(error, path).into_error()
}

/// Создаёт папку. Занятое имя — отказ `exists`; то, что под ним лежит, не
/// меняется. Права новой папки — `755` с учётом umask сервера.
pub fn create_folder(
    store: &Store,
    server_id: &str,
    path: &str,
    operation_id: Option<&str>,
) -> Result<(), String> {
    let path = remote_path(path)?;
    new_entry(&path).map_err(FileFailure::into_error)?;
    with_client(store, server_id, operation_id, |client, _profile| {
        client.check_cancelled()?;
        let sftp = client.sftp()?;
        if is_taken(&sftp, &path) {
            return Err(FileFailure::new(FileReason::Exists, &path).into_error());
        }
        sftp.mkdir(&path, 0o755)
            .map_err(|error| creation_failure(&sftp, &path, &error))
    })
}

/// Создаёт пустой файл. Сервер открывает путь только на создание: файл,
/// появившийся в последний момент, не открывается и не обрезается. Права
/// нового файла — `644` с учётом umask сервера.
pub fn create_file(
    store: &Store,
    server_id: &str,
    path: &str,
    operation_id: Option<&str>,
) -> Result<(), String> {
    let path = remote_path(path)?;
    new_entry(&path).map_err(FileFailure::into_error)?;
    with_client(store, server_id, operation_id, |client, _profile| {
        client.check_cancelled()?;
        let sftp = client.sftp()?;
        if is_taken(&sftp, &path) {
            return Err(FileFailure::new(FileReason::Exists, &path).into_error());
        }
        sftp.open_mode(
            &path,
            OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
            0o644,
            OpenType::File,
        )
        .map(|_| ())
        .map_err(|error| creation_failure(&sftp, &path, &error))
    })
}

/// Меняет имя записи внутри её папки. Занятое имя — отказ `exists`: запрос
/// уходит без разрешения на замену, и сервер сам не заменит запись, которая
/// появилась после проверки. Ссылка переименовывается сама, а не её цель.
pub fn rename_path(
    store: &Store,
    server_id: &str,
    path: &str,
    new_name: &str,
    operation_id: Option<&str>,
) -> Result<(), String> {
    let path = remote_path(path)?;
    check_deletable(&path)
        .map_err(|_| FileFailure::new(FileReason::ProtectedPath, &path).into_error())?;
    let folder = path.parent().unwrap_or(Path::new("/")).to_path_buf();
    check_name(new_name, &folder).map_err(FileFailure::into_error)?;
    let destination = folder.join(new_name);
    with_client(store, server_id, operation_id, |client, _profile| {
        client.check_cancelled()?;
        let sftp = client.sftp()?;
        sftp.lstat(&path)
            .map_err(|error| FileFailure::from_sftp(&error, &path).into_error())?;
        if destination == path {
            return Ok(());
        }
        if is_taken(&sftp, &destination) {
            return Err(FileFailure::new(FileReason::Exists, &destination).into_error());
        }
        sftp.rename(&path, &destination, Some(RenameFlags::empty()))
            .map_err(|error| creation_failure(&sftp, &destination, &error))
    })
}

/// Собирает итог действия над несколькими путями: `act` вызывается для
/// каждого по порядку до первой неудачи. `Ok(false)` — путь пропущен.
fn batch(
    paths: &[PathBuf],
    mut act: impl FnMut(&Path) -> Result<bool, FileFailure>,
) -> BatchOutcome {
    let mut outcome = BatchOutcome {
        done: 0,
        total: paths.len(),
        skipped: Vec::new(),
        stopped: None,
    };
    for path in paths {
        match act(path) {
            Ok(true) => outcome.done += 1,
            Ok(false) => outcome.skipped.push(path.to_string_lossy().to_string()),
            Err(failure) => {
                outcome.stopped = Some(failure);
                break;
            }
        }
    }
    outcome
}

/// Проверяет пути действия над несколькими записями: каждый записан целиком,
/// и ни один не корень и не кончается косой чертой.
fn batch_paths(paths: &[String]) -> Result<Vec<PathBuf>, String> {
    paths
        .iter()
        .map(|path| {
            let path = remote_path(path)?;
            check_deletable(&path)
                .map_err(|_| FileFailure::new(FileReason::ProtectedPath, &path).into_error())?;
            Ok(path)
        })
        .collect()
}

/// Удаляет файлы и папки со всем содержимым, по порядку, до первой неудачи.
///
/// Необратимо. Ссылка удаляется сама, её цель остаётся. Итог говорит, сколько
/// путей удалено целиком и на каком действие остановилось; папка, на которой
/// оно остановилось или было отменено, может быть удалена частично.
pub fn delete_paths(
    store: &Store,
    server_id: &str,
    paths: &[String],
    operation_id: Option<&str>,
) -> Result<BatchOutcome, String> {
    let paths = batch_paths(paths)?;
    with_client(store, server_id, operation_id, |client, _profile| {
        client.check_cancelled()?;
        let cancellation = client.cancellation_token();
        let sftp = client.sftp()?;
        Ok(batch(&paths, |path| {
            delete_remote(&sftp, path, cancellation.as_ref()).map(|()| true)
        }))
    })
}

/// Читает владельца или группу: имя или номер, без знаков, которые оболочка
/// или `chown` поняли бы по-своему. Пустая строка — «не менять».
fn parse_owner(text: &str) -> Result<Option<&str>, ()> {
    if text.is_empty() {
        return Ok(None);
    }
    let body = text.strip_suffix('$').unwrap_or(text);
    let first = body.bytes().next().ok_or(())?;
    let valid = text.len() <= 64
        && (first.is_ascii_alphanumeric() || first == b'_')
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'));
    if valid {
        Ok(Some(text))
    } else {
        Err(())
    }
}

/// Команда смены владельца и группы самой записи, не цели ссылки (`-h`).
/// `None`, если менять нечего.
fn ownership_command(owner: Option<&str>, group: Option<&str>, path: &Path) -> Option<String> {
    let path = quote_shell(&path.to_string_lossy());
    match (owner, group) {
        (Some(owner), Some(group)) => Some(format!(
            "chown -h -- {} {path}",
            quote_shell(&format!("{owner}:{group}"))
        )),
        (Some(owner), None) => Some(format!("chown -h -- {} {path}", quote_shell(owner))),
        (None, Some(group)) => Some(format!("chgrp -h -- {} {path}", quote_shell(group))),
        (None, None) => None,
    }
}

/// Меняет права, владельца и группу записей, по порядку, до первой неудачи.
/// Пустое значение означает «не менять».
///
/// Права меняются через SFTP от пользователя соединения и только поле прав;
/// к ссылке они не применяются (достались бы её цели), такая запись попадает
/// в `skipped`. Владелец и группа меняются от root командой `chown -h`: у
/// ссылки меняется сама ссылка. Не рекурсивно.
pub fn change_access(
    store: &Store,
    server_id: &str,
    paths: &[String],
    mode: &str,
    owner: &str,
    group: &str,
    operation_id: Option<&str>,
) -> Result<BatchOutcome, String> {
    let paths = batch_paths(paths)?;
    let first = paths.first().cloned().unwrap_or_default();
    let mode = if mode.trim().is_empty() {
        None
    } else {
        Some(parse_mode(mode).map_err(|_| {
            FileFailure::with_detail(FileReason::InvalidMode, &first, mode).into_error()
        })?)
    };
    let invalid_owner =
        |text: &str| FileFailure::with_detail(FileReason::InvalidOwner, &first, text).into_error();
    let owner = parse_owner(owner).map_err(|()| invalid_owner(owner))?;
    let group = parse_owner(group).map_err(|()| invalid_owner(group))?;
    with_client(store, server_id, operation_id, |client, profile| {
        client.check_cancelled()?;
        let cancellation = client.cancellation_token();
        Ok(batch(&paths, |path| {
            ensure_not_cancelled(cancellation.as_ref())
                .map_err(|error| FileFailure::from_error(error, path))?;
            let mut applied = true;
            if let Some(mode) = mode {
                let sftp = client
                    .sftp()
                    .map_err(|error| FileFailure::from_error(error, path))?;
                let stat = sftp
                    .lstat(path)
                    .map_err(|error| FileFailure::from_sftp(&error, path))?;
                if entry_kind(stat.perm) == EntryKind::Symlink {
                    applied = false;
                } else {
                    // Только права: по прежнему размеру сервер обрезал бы
                    // файл, в который сейчас пишут.
                    let change = FileStat {
                        perm: Some(mode),
                        size: None,
                        uid: None,
                        gid: None,
                        atime: None,
                        mtime: None,
                    };
                    sftp.setstat(path, change)
                        .map_err(|error| FileFailure::from_sftp(&error, path))?;
                }
            }
            if let Some(command) = ownership_command(owner, group, path) {
                execute_privileged(client, profile, store, &command)
                    .map_err(|error| FileFailure::from_error(error, path))?;
            }
            Ok(applied)
        }))
    })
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

    /// Запись папки для проверок порядка.
    fn entry(name: &str, kind: EntryKind, size: Option<u64>, modified: Option<i64>) -> FolderEntry {
        FolderEntry {
            name: name.to_string(),
            path: format!("/srv/{name}"),
            kind,
            size_bytes: size,
            modified_at: modified,
            mode: Some(0o644),
            uid: Some(0),
            gid: Some(0),
            owner: None,
            group: None,
            hidden: name.starts_with('.'),
            link: None,
        }
    }

    /// Запрос страницы папки с остальными полями по умолчанию.
    fn request(change: serde_json::Value) -> FolderRequest {
        let mut value = serde_json::json!({ "path": "/srv", "limit": 100 });
        value
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }

    /// Имена страницы по порядку.
    fn names(arranged: &Arranged) -> Vec<&str> {
        arranged
            .items
            .iter()
            .map(|entry| entry.name.as_str())
            .collect()
    }

    /// Папка с записями всех видов.
    fn sample() -> Vec<FolderEntry> {
        vec![
            entry("b.txt", EntryKind::File, Some(30), Some(3)),
            entry("Zeta", EntryKind::Directory, None, Some(9)),
            entry("a.txt", EntryKind::File, Some(30), Some(1)),
            entry(".env", EntryKind::File, Some(5), Some(7)),
            entry("alpha", EntryKind::Directory, None, Some(2)),
            entry("link", EntryKind::Symlink, Some(4), None),
            entry("C.log", EntryKind::File, Some(900), Some(5)),
        ]
    }

    /// Папки идут первыми при любом столбце и направлении.
    #[test]
    fn folders_come_first_in_every_order() {
        let shown = |change| {
            let arranged = arrange(sample(), &request(change));
            names(&arranged).join(" ")
        };
        assert_eq!(
            shown(serde_json::json!({})),
            "alpha Zeta a.txt b.txt C.log link"
        );
        assert_eq!(
            shown(serde_json::json!({ "descending": true })),
            "Zeta alpha link C.log b.txt a.txt"
        );
        assert_eq!(
            shown(serde_json::json!({ "sort": "size" })),
            "alpha Zeta link a.txt b.txt C.log"
        );
        // Равные размеры остаются в порядке имён: порядок устойчив между страницами.
        assert_eq!(
            shown(serde_json::json!({ "sort": "size", "descending": true })),
            "alpha Zeta C.log a.txt b.txt link"
        );
        // Запись без времени стоит в конце при обоих направлениях.
        assert_eq!(
            shown(serde_json::json!({ "sort": "modified" })),
            "alpha Zeta a.txt b.txt C.log link"
        );
        assert_eq!(
            shown(serde_json::json!({ "sort": "modified", "descending": true })),
            "Zeta alpha C.log b.txt a.txt link"
        );
    }

    /// Скрытые считаются всегда, а показываются по просьбе; поиск не смотрит
    /// на регистр и охватывает всю папку.
    #[test]
    fn hidden_entries_are_counted_and_the_search_ignores_case() {
        let arranged = arrange(sample(), &request(serde_json::json!({})));
        assert_eq!((arranged.total, arranged.hidden_count), (6, 1));
        let arranged = arrange(
            sample(),
            &request(serde_json::json!({ "showHidden": true })),
        );
        assert_eq!((arranged.total, arranged.hidden_count), (7, 1));
        assert_eq!(names(&arranged)[2], ".env");
        let arranged = arrange(sample(), &request(serde_json::json!({ "filter": "TXT" })));
        assert_eq!(names(&arranged), ["a.txt", "b.txt"]);
        assert_eq!((arranged.total, arranged.has_more), (2, false));
        let arranged = arrange(
            sample(),
            &request(serde_json::json!({ "filter": "nothing" })),
        );
        assert_eq!((arranged.total, arranged.items.len()), (0, 0));
    }

    /// Страницы покрывают папку без пропусков и повторов.
    #[test]
    fn pages_cover_the_folder_once() {
        let whole = arrange(sample(), &request(serde_json::json!({})));
        let mut collected = Vec::new();
        for offset in [0, 4, 8] {
            let page = arrange(
                sample(),
                &request(serde_json::json!({ "offset": offset, "limit": 4 })),
            );
            assert_eq!(page.has_more, offset == 0, "offset {offset}");
            assert_eq!(page.total, 6);
            collected.extend(page.items);
        }
        assert_eq!(collected, whole.items);
    }

    /// Вид и свойства записи берутся из ответа сервера; размера у папки нет.
    #[test]
    fn a_folder_entry_is_described_by_its_mode() {
        for (perm, kind, size) in [
            (Some(0o100644), EntryKind::File, Some(5)),
            (Some(0o040755), EntryKind::Directory, None),
            (Some(0o120777), EntryKind::Symlink, Some(5)),
            (Some(0o140755), EntryKind::Other, Some(5)),
            (None, EntryKind::File, Some(5)),
        ] {
            let stat = FileStat {
                size: Some(5),
                uid: Some(1000),
                gid: None,
                perm,
                atime: None,
                mtime: Some(7),
            };
            let entry = folder_entry(Path::new("/srv"), Path::new(".my file "), &stat).unwrap();
            assert_eq!(
                (entry.name.as_str(), entry.path.as_str()),
                (".my file ", "/srv/.my file ")
            );
            assert_eq!(
                (entry.kind, entry.size_bytes, entry.hidden),
                (kind, size, true)
            );
            assert_eq!(
                (entry.uid, entry.gid, entry.modified_at),
                (Some(1000), None, Some(7))
            );
        }
        let special = FileStat {
            size: None,
            uid: None,
            gid: None,
            perm: Some(0o104755),
            atime: None,
            mtime: None,
        };
        let entry = folder_entry(Path::new("/"), Path::new("su"), &special).unwrap();
        assert_eq!((entry.mode, entry.path.as_str()), (Some(0o4755), "/su"));
    }

    /// Имена читаются из первого и третьего полей; мусор пропускается, при
    /// повторе номера остаётся первое имя.
    #[test]
    fn names_are_read_from_passwd_lines() {
        let names = parse_names(
            "root:x:0:0:root:/root:/bin/sh\n# comment:x:5:5\ntoor:x:0:0::/root:/bin/sh\n\
             www-data:x:33:33::/var/www:/usr/sbin/nologin\nbroken line\n:x:7:7\nbad:x:seven:7\n\
             wheel:x:10:root,app\n",
        );
        assert_eq!(names.get(&0).map(String::as_str), Some("root"));
        assert_eq!(names.get(&33).map(String::as_str), Some("www-data"));
        assert_eq!(names.get(&10).map(String::as_str), Some("wheel"));
        assert_eq!(names.len(), 3);
        assert!(parse_names("").is_empty());
    }

    /// Имя новой записи называет одну запись своей папки.
    #[test]
    fn a_new_name_names_one_entry() {
        for name in ["a", " a ", "a b", ".env", "файл", "..."] {
            assert!(check_name(name, Path::new("/srv")).is_ok(), "{name:?}");
        }
        for name in ["", ".", "..", "a/b", "/a", "a/", "a\0b"] {
            let failure = check_name(name, Path::new("/srv")).unwrap_err();
            assert_eq!(failure.reason, FileReason::InvalidName, "{name:?}");
        }
        assert!(new_entry(Path::new("/srv/new")).is_ok());
        assert!(new_entry(Path::new("/new")).is_ok());
        for path in ["/", "/srv/", "/srv//"] {
            assert!(new_entry(Path::new(path)).is_err(), "{path}");
        }
    }

    /// Владелец — имя или номер без знаков, которые поняла бы оболочка или
    /// `chown`.
    #[test]
    fn an_owner_is_a_plain_name_or_number() {
        assert_eq!(parse_owner(""), Ok(None));
        for text in ["root", "0", "www-data", "_apt", "a.b", "machine$", "1000"] {
            assert_eq!(parse_owner(text), Ok(Some(text)), "{text}");
        }
        for text in [
            " ",
            "a b",
            "a:b",
            "-R",
            "a;b",
            "$",
            "a$b",
            "$(id)",
            "имя",
            &"a".repeat(65),
        ] {
            assert_eq!(parse_owner(text), Err(()), "{text}");
        }
    }

    /// Команда меняет саму запись и не даёт пути стать ключом.
    #[test]
    fn the_ownership_command_changes_the_entry_itself() {
        let path = Path::new("/srv/it's -R");
        assert_eq!(
            ownership_command(Some("app"), Some("www"), path).as_deref(),
            Some("chown -h -- 'app:www' '/srv/it'\\''s -R'")
        );
        assert_eq!(
            ownership_command(Some("app"), None, path).as_deref(),
            Some("chown -h -- 'app' '/srv/it'\\''s -R'")
        );
        assert_eq!(
            ownership_command(None, Some("www"), path).as_deref(),
            Some("chgrp -h -- 'www' '/srv/it'\\''s -R'")
        );
        assert_eq!(ownership_command(None, None, path), None);
    }

    /// Действие над несколькими путями останавливается на первой неудаче и
    /// считает только сделанное.
    #[test]
    fn a_batch_stops_at_the_first_failure() {
        let paths: Vec<PathBuf> = ["/a", "/b", "/c", "/d"].iter().map(PathBuf::from).collect();
        let mut visited = Vec::new();
        let outcome = batch(&paths, |path| {
            visited.push(path.to_path_buf());
            match path.to_str() {
                Some("/b") => Ok(false),
                Some("/c") => Err(FileFailure::new(FileReason::PermissionDenied, path)),
                _ => Ok(true),
            }
        });
        assert_eq!(visited.len(), 3);
        assert_eq!((outcome.done, outcome.total), (1, 4));
        assert_eq!(outcome.skipped, ["/b"]);
        let stopped = outcome.stopped.unwrap();
        assert_eq!(
            (stopped.reason, stopped.path.as_str()),
            (FileReason::PermissionDenied, "/c")
        );
        let whole = batch(&paths, |_| Ok(true));
        assert_eq!((whole.done, whole.stopped), (4, None));
    }

    /// Корень и путь с косой чертой в конце не попадают ни в одно действие.
    #[test]
    fn protected_paths_are_rejected_before_the_connection() {
        for paths in [vec!["/srv/a", "/"], vec!["/srv/link/"], vec!["relative"]] {
            let paths: Vec<String> = paths.into_iter().map(str::to_string).collect();
            assert!(batch_paths(&paths).is_err(), "{paths:?}");
        }
        assert_eq!(
            batch_paths(&["/srv/a ".to_string()]).unwrap(),
            [PathBuf::from("/srv/a ")]
        );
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
    /// Причина отказа из ошибки с пометкой.
    fn reason<T: std::fmt::Debug>(result: Result<T, String>) -> FileReason {
        let error = result.unwrap_err();
        FileFailure::parse(&error)
            .unwrap_or_else(|| panic!("no reason in {error}"))
            .reason
    }

    /// Страница папки сервера с остальными полями запроса по умолчанию.
    fn folder(live: &Live, id: &str, path: &str) -> Result<FolderPage, String> {
        let request = serde_json::from_value(serde_json::json!({ "path": path, "limit": 100 }));
        list_folder(&live.store, id, &request.unwrap(), None)
    }

    /// Ссылки показаны с целью, владелец назван именем, а причина нечитаемой
    /// папки названа кодом.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_folder_is_listed_with_links_and_owner_names() {
        let mut client = connect();
        let dir = workspace(&mut client, "folder");
        sh(
            &mut client,
            &format!(
                "cd '{dir}' && mkdir sub closed && echo 12345 > file && ln -s sub to-dir && ln -s file to-file \
                 && ln -s nowhere broken && chown 4321:4321 file && chmod 700 closed && chmod 755 '{dir}'"
            ),
        );
        let live = Live::new();
        let id = live.trusted_server(2221).id;
        let page = folder(&live, &id, &dir).unwrap();
        assert_eq!(
            (page.total, page.hidden_count, page.truncated),
            (6, 0, false)
        );
        let found = |name: &str| page.items.iter().find(|entry| entry.name == name).unwrap();
        assert_eq!(page.items[0].kind, EntryKind::Directory);
        let end = |name: &str| {
            found(name)
                .link
                .as_ref()
                .map(|link| (link.target.as_str(), link.end))
        };
        assert_eq!(end("to-dir"), Some(("sub", LinkEnd::Directory)));
        assert_eq!(end("to-file"), Some(("file", LinkEnd::File)));
        assert_eq!(end("broken"), Some(("nowhere", LinkEnd::Broken)));
        assert_eq!(end("sub"), None);
        assert_eq!(found("sub").owner.as_deref(), Some("root"));
        assert_eq!(found("sub").group.as_deref(), Some("root"));
        assert_eq!(
            (found("file").uid, found("file").owner.as_deref()),
            (Some(4321), None)
        );
        assert_eq!(
            (found("file").size_bytes, found("closed").mode),
            (Some(6), Some(0o700))
        );

        // Папка открывается и по пути через ссылку.
        assert_eq!(
            folder(&live, &id, &format!("{dir}/to-dir")).unwrap().total,
            0
        );
        assert_eq!(
            reason(folder(&live, &id, &format!("{dir}/file"))),
            FileReason::NotDirectory
        );
        assert_eq!(
            reason(folder(&live, &id, &format!("{dir}/gone"))),
            FileReason::NotFound
        );
        let user = live.trusted_server_as(2221, "cshuser").id;
        assert_eq!(
            reason(folder(&live, &user, &format!("{dir}/closed"))),
            FileReason::PermissionDenied
        );
        assert_eq!(folder(&live, &user, &dir).unwrap().total, 6);
    }

    /// Создание и переименование не трогают то, что уже лежит под именем.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_creating_and_renaming_spare_what_exists() {
        let mut client = connect();
        let dir = workspace(&mut client, "create");
        sh(
            &mut client,
            &format!("cd '{dir}' && echo keep > taken && echo mine > mine && mkdir real && echo in > real/a && ln -s real link && ln -s nowhere broken"),
        );
        let live = Live::new();
        let id = live.trusted_server(2221).id;
        let at = |name: &str| format!("{dir}/{name}");
        let file = |name: &str| create_file(&live.store, &id, &at(name), None);
        let make = |name: &str| create_folder(&live.store, &id, &at(name), None);
        let rename = |name: &str, to: &str| rename_path(&live.store, &id, &at(name), to, None);

        for name in ["taken", "real", "link", "broken"] {
            assert_eq!(reason(file(name)), FileReason::Exists, "file {name}");
            assert_eq!(reason(make(name)), FileReason::Exists, "folder {name}");
            assert_eq!(
                reason(rename("mine", name)),
                FileReason::Exists,
                "rename to {name}"
            );
        }
        assert_eq!(
            sh(
                &mut client,
                &format!("cat '{dir}/taken' '{dir}/mine' '{dir}/real/a'")
            ),
            "keep\nmine\nin"
        );
        assert_eq!(
            sh(&mut client, &format!("readlink '{dir}/broken'")),
            "nowhere"
        );

        assert_eq!(file("new file "), Ok(()));
        assert_eq!(make("new folder"), Ok(()));
        assert_eq!(
            sh(
                &mut client,
                &format!("stat -c '%a %s' '{dir}/new file ' && stat -c %a '{dir}/new folder'")
            ),
            "644 0\n755"
        );
        for name in ["a/b", "..", ""] {
            assert_eq!(
                reason(rename("mine", name)),
                FileReason::InvalidName,
                "{name:?}"
            );
        }
        assert_eq!(reason(file("missing/child")), FileReason::NotFound);
        assert_eq!(reason(rename("gone", "other")), FileReason::NotFound);
        assert_eq!(rename("mine", "mine"), Ok(()));

        // Переименовывается сама ссылка, а не папка, на которую она ведёт.
        assert_eq!(rename("link", "moved"), Ok(()));
        assert_eq!(
            sh(
                &mut client,
                &format!("readlink '{dir}/moved' && cat '{dir}/real/a'")
            ),
            "real\nin"
        );
        assert_eq!(rename("real", "renamed"), Ok(()));
        assert_eq!(sh(&mut client, &format!("cat '{dir}/renamed/a'")), "in");

        // Без права записи в папку причина — «нет прав».
        let user = live.trusted_server_as(2221, "cshuser").id;
        sh(&mut client, &format!("chmod 755 '{dir}'"));
        assert_eq!(
            reason(create_folder(&live.store, &user, &at("denied"), None)),
            FileReason::PermissionDenied
        );
        assert_eq!(
            reason(create_file(&live.store, &user, &at("denied"), None)),
            FileReason::PermissionDenied
        );
    }

    /// Удаление нескольких путей останавливается на первой неудаче и говорит,
    /// сколько удалено.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_deleting_several_paths_reports_where_it_stopped() {
        let mut client = connect();
        let dir = workspace(&mut client, "delete-many");
        sh(
            &mut client,
            &format!(
                "cd '{dir}' && mkdir open locked && touch open/a open/b locked/c open/d \
                 && mkdir open/tree && touch open/tree/x && chown -R cshuser open && chmod 755 '{dir}' locked"
            ),
        );
        let live = Live::new();
        let user = live.trusted_server_as(2221, "cshuser").id;
        let paths = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| format!("{dir}/{name}")).collect()
        };
        let outcome = delete_paths(
            &live.store,
            &user,
            &paths(&["open/a", "open/tree", "locked/c", "open/d"]),
            None,
        )
        .unwrap();
        assert_eq!((outcome.done, outcome.total), (2, 4));
        let stopped = outcome.stopped.unwrap();
        assert_eq!(stopped.reason, FileReason::PermissionDenied);
        assert_eq!(stopped.path, format!("{dir}/locked/c"));
        assert_eq!(
            sh(
                &mut client,
                &format!("ls '{dir}/open' '{dir}/locked' | tr '\\n' ' '")
            )
            .trim(),
            format!("{dir}/locked: c  {dir}/open: b d")
        );

        let whole = delete_paths(&live.store, &user, &paths(&["open/b", "open/d"]), None).unwrap();
        assert_eq!((whole.done, whole.stopped), (2, None));
        let gone = delete_paths(&live.store, &user, &paths(&["open/gone"]), None).unwrap();
        assert_eq!(
            gone.stopped.map(|failure| failure.reason),
            Some(FileReason::NotFound)
        );
        assert!(delete_paths(
            &live.store,
            &user,
            &[format!("{dir}/open"), "/".to_string()],
            None
        )
        .is_err());
        assert_eq!(
            sh(&mut client, &format!("test -d '{dir}/open' && echo there")),
            "there"
        );
    }

    /// Права не проходят сквозь ссылку, владелец меняется без прав, пустое
    /// значение ничего не меняет.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_access_changes_only_what_was_asked() {
        let mut client = connect();
        let dir = workspace(&mut client, "access");
        sh(
            &mut client,
            &format!("cd '{dir}' && echo x > script && chmod 755 script && echo y > plain && chmod 600 plain && ln -s script link"),
        );
        let live = Live::new();
        let id = live.trusted_server(2221).id;
        let paths = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| format!("{dir}/{name}")).collect()
        };
        let change = |names: &[&str], mode: &str, owner: &str, group: &str| {
            change_access(&live.store, &id, &paths(names), mode, owner, group, None)
        };
        let state = |client: &mut SshClient, name: &str| {
            sh(client, &format!("stat -c '%a %U:%G' '{dir}/{name}'"))
        };

        // Ничего не задано — ничего не меняется.
        let untouched = change(&["script", "plain"], "", "", "").unwrap();
        assert_eq!(
            (untouched.done, untouched.skipped.len(), untouched.stopped),
            (2, 0, None)
        );
        assert_eq!(state(&mut client, "script"), "755 root:root");

        // Только владелец: права обоих файлов прежние.
        let owned = change(&["script", "plain"], "", "app", "").unwrap();
        assert_eq!((owned.done, owned.stopped), (2, None));
        assert_eq!(state(&mut client, "script"), "755 app:root");
        assert_eq!(state(&mut client, "plain"), "600 app:root");
        assert_eq!(change(&["plain"], "", "", "app").unwrap().done, 1);
        assert_eq!(state(&mut client, "plain"), "600 app:app");

        // Ссылка: права цели не меняются, владелец меняется у самой ссылки.
        let linked = change(&["link", "plain"], "640", "0", "0").unwrap();
        assert_eq!((linked.done, linked.stopped.clone()), (1, None));
        assert_eq!(linked.skipped, [format!("{dir}/link")]);
        assert_eq!(state(&mut client, "script"), "755 app:root");
        assert_eq!(state(&mut client, "plain"), "640 root:root");
        sh(
            &mut client,
            &format!("chown app '{dir}/script' && chown -h root '{dir}/link'"),
        );
        assert_eq!(change(&["link"], "", "app", "").unwrap().done, 1);
        assert_eq!(sh(&mut client, &format!("stat -c %U '{dir}/link'")), "app");

        assert_eq!(
            reason(change(&["plain"], "999", "", "")),
            FileReason::InvalidMode
        );
        assert_eq!(
            reason(change(&["plain"], "", "a b", "")),
            FileReason::InvalidOwner
        );
        assert_eq!(
            reason(change(&["plain"], "", "", "$(id)")),
            FileReason::InvalidOwner
        );
        let unknown = change(&["script", "plain"], "", "no-such-user", "").unwrap();
        assert_eq!(
            (unknown.done, unknown.stopped.map(|failure| failure.reason)),
            (0, Some(FileReason::Other))
        );
        assert_eq!(state(&mut client, "plain"), "640 root:root");
    }
}
