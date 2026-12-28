//! Загрузка файла или папки на сервер.
//!
//! Сначала проверка, потом запись. Локальная папка обходится целиком
//! (`local_tree`), каталоги назначения на сервере сверяются через `lstat`, и
//! только после этого уходит первый файл. Папка ложится в подкаталог со своим
//! именем, а не россыпью в каталог назначения, и не пишет через символические
//! ссылки, лежащие на сервере на месте её каталогов (`docs/AUDIT.md`, пункт 1.6).
//!
//! Каждый файл записывается через `remote_write::replace_file`. Загрузка папки
//! не атомарна: при отмене или ошибке уже переданные файлы остаются на
//! сервере.

use super::{Report, Transfer};
use crate::local_path::expand_home;
use crate::remote_write::{
    replace_file, write_failure, Expected, Links, NewFileMode, SshRemote, Verify,
};
use crate::server_files::{is_missing, EntryKind, ServerFiles};
use crate::server_path::ServerPath;
use crate::ssh::{with_long_work_client, Cancellation};
use crate::storage::Store;
use crate::AppError;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Сколько путей совпавших файлов показывается в вопросе о замене.
const LISTED_CONFLICTS: usize = 5;

/// Файл локальной папки: путь относительно папки и размер.
#[derive(Debug, PartialEq, Eq)]
struct LocalFile {
    relative: PathBuf,
    size: u64,
}

/// Содержимое локальной папки, прочитанное одним обходом. Пути относительны,
/// каталог всегда стоит раньше своих подкаталогов.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct LocalTree {
    directories: Vec<PathBuf>,
    files: Vec<LocalFile>,
}

/// Что загружается: один файл или папка.
#[derive(Debug, PartialEq, Eq)]
enum Content {
    File { size: u64 },
    Folder(LocalTree),
}

/// План загрузки, составленный до обращения к серверу.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct UploadPlan {
    /// Локальный файл или папка.
    source: PathBuf,
    /// Имя, под которым источник появится в каталоге назначения.
    name: OsString,
    content: Content,
}

impl UploadPlan {
    /// Читает источник загрузки. Ошибка означает, что на сервер ничего не
    /// отправлено: источника нет, у него нет имени, либо в папке есть то, что
    /// загрузить нельзя (см. `local_tree`).
    pub(super) fn read(source: &Path) -> Result<Self, AppError> {
        let metadata = fs::metadata(source)
            .map_err(|error| format!("Could not read {}: {error}", source.display()))?;
        // Имя проверяется до обхода папки: без имени её пришлось бы высыпать
        // в каталог назначения, а обходить корень диска ради отказа незачем.
        let Some(name) = source.file_name().filter(|name| !name.is_empty()) else {
            return Err(if metadata.is_dir() {
                format!(
                    "{} has no name of its own (it is the root of a disk or ends with ..), so it cannot be uploaded as a folder. Choose the folder by its own path.",
                    source.display()
                ).into()
            } else {
                "Choose a local file to upload".into()
            });
        };
        let content = if metadata.is_dir() {
            Content::Folder(local_tree(source)?)
        } else if metadata.is_file() {
            Content::File {
                size: metadata.len(),
            }
        } else {
            return Err(not_a_regular_file(source).into());
        };
        Ok(Self {
            source: source.to_path_buf(),
            name: name.to_os_string(),
            content,
        })
    }

    /// Размер каждого файла, который будет передан.
    pub(super) fn sizes(&self) -> Vec<u64> {
        match &self.content {
            Content::File { size } => vec![*size],
            Content::Folder(tree) => tree.files.iter().map(|file| file.size).collect(),
        }
    }
}

/// Текст отказа для сокета, именованного канала и устройства.
fn not_a_regular_file(path: &Path) -> String {
    format!(
        "{} is not a regular file or a folder (it is a socket, a pipe or a device), so nothing was uploaded.",
        path.display()
    )
}

/// Обходит локальную папку один раз и возвращает её каталоги и файлы.
///
/// Ошибка означает, что папку нельзя загрузить целиком, и называет запись:
/// нечитаемый каталог, ссылку на папку, ссылку в никуда, особый файл. Молча
/// пропустить такую запись значило бы сообщить об успехе неполной загрузки, а
/// наткнуться на неё посередине — оставить на сервере половину папки. Ссылка
/// на обычный файл загружается как файл.
pub(super) fn local_tree(source: &Path) -> Result<LocalTree, AppError> {
    let mut tree = LocalTree::default();
    for entry in WalkDir::new(source).sort_by_file_name() {
        let entry = entry.map_err(|error| {
            let path = error
                .path()
                .map_or_else(|| source.display().to_string(), |p| p.display().to_string());
            let reason = error
                .io_error()
                .map_or_else(|| error.to_string(), ToString::to_string);
            format!("Could not read {path}: {reason}. Nothing was uploaded.")
        })?;
        let path = entry.path();
        let relative = path
            .strip_prefix(source)
            .map_err(|error| error.to_string())?;
        if relative.as_os_str().is_empty() {
            continue;
        }
        let file_type = entry.file_type();
        if file_type.is_dir() {
            tree.directories.push(relative.to_path_buf());
            continue;
        }
        let size = if file_type.is_file() {
            entry
                .metadata()
                .map_err(|error| {
                    format!(
                        "Could not read {}: {error}. Nothing was uploaded.",
                        path.display()
                    )
                })?
                .len()
        } else if file_type.is_symlink() {
            let target = fs::metadata(path).map_err(|error| {
                format!(
                    "{} is a link that could not be followed ({error}), so nothing was uploaded.",
                    path.display()
                )
            })?;
            if target.is_dir() {
                return Err(format!(
                    "{} is a link to a folder. Folder uploads do not follow such links, so nothing was uploaded.",
                    path.display()
                ).into());
            }
            if !target.is_file() {
                return Err(not_a_regular_file(path).into());
            }
            target.len()
        } else {
            return Err(not_a_regular_file(path).into());
        };
        tree.files.push(LocalFile {
            relative: relative.to_path_buf(),
            size,
        });
    }
    Ok(tree)
}

/// Что лежит на сервере по пути, если по ссылке не идти; `None` — ничего. Любая
/// ошибка, кроме «нет такого пути», возвращается: по ней нельзя решить, что
/// путь свободен.
fn occupant(sftp: &ServerFiles, path: &ServerPath) -> Result<Option<EntryKind>, AppError> {
    match sftp.lstat(path) {
        Ok(stat) => Ok(Some(EntryKind::of(&stat))),
        Err(error) if is_missing(error.code()) => Ok(None),
        Err(error) => Err(format!("Could not inspect {path}: {error}").into()),
    }
}

/// Текст отказа, когда на месте каталога загружаемой папки лежит ссылка.
fn linked_directory(path: &ServerPath) -> String {
    format!(
        "{} is a symbolic link on the server, and uploading the folder would write into the folder it points to. Upload into that folder directly, or remove the link first.",
        path
    )
}

/// Текст отказа, когда там, где нужен каталог, лежит файл.
fn occupied_directory(path: &ServerPath) -> String {
    format!(
        "{} already exists on the server and is not a folder, so nothing can be uploaded into it.",
        path
    )
}

/// Текст отказа, когда загрузка файла попала бы в цель ссылки. Диалог замены
/// показывает только путь ссылки, а записано было бы в файл, на который она
/// указывает: так чужая ссылка направила бы загрузку от root куда угодно.
fn linked_file(path: &ServerPath) -> String {
    format!(
        "{} is a symbolic link, and uploading over it would write into the file it points to. Upload to that file itself, or delete the link first.",
        path
    )
}

/// Проверяет каталоги загружаемой папки на сервере, ничего не меняя, и
/// возвращает те, что уже есть (пути относительно `top`; сам `top` — пустой
/// путь).
///
/// Ссылка или файл на месте каталога — отказ: до записи первого файла, чтобы
/// на сервере не осталась половина папки. Под каталогом, которого нет, ничего
/// быть не может, поэтому его подкаталоги не запрашиваются.
fn existing_directories(
    sftp: &ServerFiles,
    top: &ServerPath,
    tree: &LocalTree,
    cancellation: &Cancellation,
) -> Result<HashSet<PathBuf>, AppError> {
    let mut existing = HashSet::new();
    let candidates =
        std::iter::once(Path::new("")).chain(tree.directories.iter().map(PathBuf::as_path));
    for relative in candidates {
        cancellation.check()?;
        let parent_exists = relative
            .parent()
            .is_none_or(|parent| existing.contains(parent));
        if !parent_exists {
            continue;
        }
        let path = top.join_local(relative)?;
        match occupant(sftp, &path)? {
            None => {}
            Some(EntryKind::Directory) => {
                existing.insert(relative.to_path_buf());
            }
            Some(EntryKind::Symlink) => return Err(linked_directory(&path).into()),
            Some(EntryKind::File | EntryKind::Other) => {
                return Err(occupied_directory(&path).into())
            }
        }
    }
    Ok(existing)
}

/// Файлы на сервере, которые загрузка заменила бы.
#[derive(Debug, Default)]
struct Conflicts {
    /// Первые `LISTED_CONFLICTS` путей, для вопроса пользователю.
    paths: Vec<String>,
    count: usize,
}

impl Conflicts {
    /// Проверяет место одного файла. Существующий файл записывается как
    /// совпадение; ссылка и каталог на его месте — отказ сразу, потому что
    /// согласие на замену их не исправит.
    fn check(
        &mut self,
        sftp: &ServerFiles,
        source: &Path,
        destination: &ServerPath,
    ) -> Result<(), AppError> {
        match occupant(sftp, destination)? {
            None => Ok(()),
            Some(EntryKind::File | EntryKind::Other) => {
                self.count += 1;
                if self.paths.len() < LISTED_CONFLICTS {
                    self.paths.push(destination.text().into_owned());
                }
                Ok(())
            }
            Some(EntryKind::Symlink) => Err(linked_file(destination).into()),
            Some(EntryKind::Directory) => Err(format!(
                "{} is a folder on the server, so the file {} cannot be uploaded in its place.",
                destination,
                source.display()
            )
            .into()),
        }
    }

    /// Превращает найденные совпадения в ошибку, по которой интерфейс задаёт
    /// вопрос о замене.
    fn into_result(self) -> Result<(), AppError> {
        if self.count == 0 {
            return Ok(());
        }
        Err(AppError::UploadConflict {
            paths: self.paths,
            count: self.count,
        })
    }
}

/// Загружает локальный файл или папку в каталог `remote_directory` сервера.
///
/// Папка ложится в подкаталог со своим именем. Без `overwrite` существующие
/// файлы не заменяются: возвращается ошибка `UploadConflict` со списком
/// путей, и на сервер ничего не пишется. Отказ по любой проверке до начала
/// записи тоже ничего не меняет на сервере; после начала уже переданные файлы
/// остаются, и вызывающий обязан перечитать каталог.
pub(crate) fn upload_path(
    store: &Store,
    server_id: &str,
    source: &str,
    remote_directory: &str,
    overwrite: bool,
    report: Report<'_>,
    operation_id: Option<&str>,
) -> Result<(), AppError> {
    let remote_root = ServerPath::parse(remote_directory)?;
    let plan = UploadPlan::read(&expand_home(source))?;
    let mut transfer = Transfer::new(report, operation_id);
    // Объём известен до соединения, и ждать его, чтобы показать, незачем.
    transfer.begin(plan.sizes());
    let result = with_long_work_client(store, server_id, operation_id, |client, _| {
        transfer.cancellation = client.cancellation_token();
        let mut remote = SshRemote::new(client)?;
        upload(&mut remote, &plan, &remote_root, overwrite, &mut transfer)
    });
    transfer.finish();
    result
}

/// Выполняет план загрузки на открытом соединении: проверки без записи, затем
/// запись.
///
/// Каталог назначения `remote_root` открыл сам пользователь, поэтому он может
/// быть ссылкой. Всё, что создаётся внутри него, по ссылкам не идёт.
pub(super) fn upload(
    remote: &mut SshRemote<'_>,
    plan: &UploadPlan,
    remote_root: &ServerPath,
    overwrite: bool,
    transfer: &mut Transfer<'_>,
) -> Result<(), AppError> {
    transfer.check()?;
    let destination = remote_root.join_local(Path::new(&plan.name))?;
    match &plan.content {
        Content::File { .. } => {
            if !overwrite {
                let mut conflicts = Conflicts::default();
                conflicts.check(remote.sftp(), &plan.source, &destination)?;
                conflicts.into_result()?;
            }
            ensure_remote_directory(remote.sftp(), remote_root, Links::Follow)?;
            upload_file(remote, &plan.source, &destination, overwrite, transfer)
        }
        Content::Folder(tree) => {
            let existing =
                existing_directories(remote.sftp(), &destination, tree, &transfer.cancellation)?;
            if !overwrite {
                let mut conflicts = Conflicts::default();
                // Под каталогом, которого на сервере нет, совпадений быть не
                // может: для новой папки это один запрос вместо запроса на
                // каждый файл.
                for file in &tree.files {
                    let parent = file.relative.parent().unwrap_or(Path::new(""));
                    if !existing.contains(parent) {
                        continue;
                    }
                    transfer.check()?;
                    conflicts.check(
                        remote.sftp(),
                        &plan.source.join(&file.relative),
                        &destination.join_local(&file.relative)?,
                    )?;
                }
                conflicts.into_result()?;
            }
            ensure_remote_directory(remote.sftp(), remote_root, Links::Follow)?;
            upload_folder(
                remote,
                &plan.source,
                tree,
                &destination,
                overwrite,
                transfer,
            )
        }
    }
}

/// Создаёт каталоги папки и загружает её файлы.
///
/// Проверки уже пройдены, но сервер мог измениться: каждый каталог снова
/// создаётся без следования по ссылке. Ошибка на этом этапе оставляет на
/// сервере то, что уже передано, и сообщение говорит об этом; отмена
/// возвращается без изменений, чтобы вызывающий узнал её.
pub(super) fn upload_folder(
    remote: &mut SshRemote<'_>,
    source: &Path,
    tree: &LocalTree,
    top: &ServerPath,
    overwrite: bool,
    transfer: &mut Transfer<'_>,
) -> Result<(), AppError> {
    let mut write = || -> Result<(), AppError> {
        ensure_remote_directory(remote.sftp(), top, Links::Refuse)?;
        for directory in &tree.directories {
            transfer.check()?;
            ensure_remote_directory(remote.sftp(), &top.join_local(directory)?, Links::Refuse)?;
        }
        for file in &tree.files {
            upload_file(
                remote,
                &source.join(&file.relative),
                &top.join_local(&file.relative)?,
                overwrite,
                transfer,
            )?;
        }
        Ok(())
    };
    write().map_err(|error| {
        if error.is_cancelled() {
            error
        } else {
            format!(
                "{error} The upload stopped part-way: whatever was uploaded before this stays on the server."
            ).into()
        }
    })
}

/// Загружает один файл через `remote_write::replace_file`.
///
/// Каталог назначения должен уже существовать. Без `overwrite` существующий
/// файл не заменяется, даже если он появился после проверки совпадений.
/// Поверх символической ссылки загрузка не пишет никогда. Отмена действует,
/// пока идёт передача; после начала замены на сервере результат возвращается
/// как есть.
fn upload_file(
    remote: &mut SshRemote<'_>,
    source: &Path,
    destination: &ServerPath,
    overwrite: bool,
    transfer: &mut Transfer<'_>,
) -> Result<(), AppError> {
    transfer.check()?;
    let source_name = source.display();
    let mut file =
        File::open(source).map_err(|error| format!("Could not read {source_name}: {error}"))?;
    if remote.is_link(destination)? {
        return Err(linked_file(destination).into());
    }
    let expected = if overwrite {
        Expected::Any
    } else {
        Expected::Absent
    };
    let outcome = replace_file(
        remote,
        destination,
        &expected,
        NewFileMode::Umask,
        Links::Refuse,
        // Размера достаточно, чтобы заметить оборванную загрузку, и серверу не
        // приходится заново читать большой файл.
        &mut |writer| {
            transfer
                .copy((&mut file, &source_name), (writer, destination))
                .map(Verify::Size)
        },
    )?;
    if let Some(error) = write_failure(destination, &outcome) {
        return Err(error.into());
    }
    transfer.file_done();
    Ok(())
}

/// Создаёт каталог на сервере или убеждается, что он уже есть.
///
/// С `Links::Follow` ссылка на каталог считается каталогом: так проверяется
/// каталог, который пользователь открыл сам. С `Links::Refuse` ссылка — отказ:
/// так создаются каталоги загружаемой папки. `mkdir` сам по ссылке не идёт,
/// различие только в проверке после неудачного `mkdir`.
///
/// Между проверкой и записью файла остаётся окно: тот, кто может писать в
/// родительский каталог, успеет подменить каталог ссылкой. Через SFTP это не
/// закрыть (см. `docs/AUDIT.md`, пункт 1.6).
fn ensure_remote_directory(
    sftp: &ServerFiles,
    path: &ServerPath,
    links: Links,
) -> Result<(), AppError> {
    let Err(mkdir_error) = sftp.mkdir(path, 0o755) else {
        return Ok(());
    };
    match links {
        Links::Follow => match sftp.stat(path) {
            Ok(stat) if EntryKind::of(&stat) == EntryKind::Directory => Ok(()),
            Ok(_) => Err(occupied_directory(path).into()),
            Err(_) => Err(format!("Could not create remote folder {path}: {mkdir_error}").into()),
        },
        Links::Refuse => match occupant(sftp, path) {
            Ok(Some(EntryKind::Directory)) => Ok(()),
            Ok(Some(EntryKind::Symlink)) => Err(linked_directory(path).into()),
            Ok(Some(EntryKind::File | EntryKind::Other)) => Err(occupied_directory(path).into()),
            Ok(None) | Err(_) => {
                Err(format!("Could not create remote folder {path}: {mkdir_error}").into())
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_transfer::tests::Scratch;

    /// Список файлов дерева в виде «путь:размер», одинаковом во всех системах.
    fn files(tree: &LocalTree) -> Vec<String> {
        let path = |file: &LocalFile| ServerPath::new("").join_local(&file.relative).unwrap();
        tree.files
            .iter()
            .map(|file| {
                format!(
                    "{}:{}",
                    path(file).text().trim_start_matches('/'),
                    file.size
                )
            })
            .collect()
    }

    /// Обход возвращает каталоги раньше их подкаталогов, а файлы с размерами.
    #[test]
    fn a_folder_is_read_into_directories_and_files() {
        let scratch = Scratch::new();
        scratch.file("site/index.html", "hello");
        scratch.file("site/css/deep/a.css", "ab");
        fs::create_dir_all(scratch.join("site/empty")).unwrap();
        let tree = local_tree(&scratch.join("site")).unwrap();
        assert_eq!(
            tree.directories,
            ["css", "css/deep", "empty"].map(PathBuf::from)
        );
        assert_eq!(files(&tree), ["css/deep/a.css:2", "index.html:5"]);
    }

    /// Ссылка на обычный файл загружается как файл с размером того файла.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_file_counts_as_a_file() {
        let scratch = Scratch::new();
        let outside = scratch.file("outside.txt", "12345678");
        fs::create_dir_all(scratch.join("site")).unwrap();
        std::os::unix::fs::symlink(&outside, scratch.join("site/link.txt")).unwrap();
        let tree = local_tree(&scratch.join("site")).unwrap();
        assert_eq!(files(&tree), ["link.txt:8"]);
    }

    /// Если сама выбранная папка — ссылка, загружается папка, на которую она
    /// ведёт, под именем ссылки: это имя выбрал пользователь.
    #[cfg(unix)]
    #[test]
    fn a_chosen_folder_that_is_a_link_is_read_through() {
        let scratch = Scratch::new();
        scratch.file("releases/42/index.html", "hello");
        std::os::unix::fs::symlink(scratch.join("releases/42"), scratch.join("current")).unwrap();
        let plan = UploadPlan::read(&scratch.join("current")).unwrap();
        assert_eq!(plan.name, OsString::from("current"));
        assert_eq!(plan.sizes(), [5]);
    }

    /// Ссылка на папку отклоняет всю загрузку и названа в сообщении.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_refuses_the_whole_upload() {
        let scratch = Scratch::new();
        scratch.file("elsewhere/a.txt", "a");
        scratch.file("site/index.html", "hello");
        std::os::unix::fs::symlink(scratch.join("elsewhere"), scratch.join("site/linked")).unwrap();
        let error = local_tree(&scratch.join("site")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("site/linked is a link to a folder"),
            "{error}"
        );
        assert!(
            error.to_string().contains("nothing was uploaded"),
            "{error}"
        );
    }

    /// Ссылка в никуда тоже отклоняет загрузку: содержимого у неё нет.
    #[cfg(unix)]
    #[test]
    fn a_broken_link_refuses_the_whole_upload() {
        let scratch = Scratch::new();
        fs::create_dir_all(scratch.join("site")).unwrap();
        std::os::unix::fs::symlink(scratch.join("missing"), scratch.join("site/gone")).unwrap();
        let error = local_tree(&scratch.join("site")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("site/gone is a link that could not be followed"),
            "{error}"
        );
    }

    /// Сокет нельзя загрузить как файл: чтение из него не кончилось бы.
    #[cfg(unix)]
    #[test]
    fn a_socket_refuses_the_whole_upload() {
        let scratch = Scratch::new();
        scratch.file("s/index.html", "hello");
        let _listener = std::os::unix::net::UnixListener::bind(scratch.join("s/sock")).unwrap();
        let error = local_tree(&scratch.join("s")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("s/sock is not a regular file or a folder"),
            "{error}"
        );
    }

    /// Подкаталог, который нельзя прочитать, не пропускается молча.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_folder_refuses_the_whole_upload() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new();
        scratch.file("site/locked/secret.txt", "x");
        let locked = scratch.join("site/locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Root читает каталог при любых правах: там проверять нечего.
        let readable_anyway = fs::read_dir(&locked).is_ok();
        let result = local_tree(&scratch.join("site"));
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if readable_anyway {
            return;
        }
        let error = result.unwrap_err();
        assert!(error.to_string().contains("site/locked"), "{error}");
        assert!(
            error.to_string().contains("Nothing was uploaded"),
            "{error}"
        );
    }

    /// Папка получает на сервере своё имя, а план знает объём передачи.
    #[test]
    fn a_folder_plan_carries_the_folder_name_and_totals() {
        let scratch = Scratch::new();
        scratch.file("site/index.html", "hello");
        scratch.file("site/css/a.css", "ab");
        let plan = UploadPlan::read(&scratch.join("site")).unwrap();
        assert_eq!(plan.name, OsString::from("site"));
        assert_eq!(plan.sizes(), [2, 5]);
        // Косая черта в конце пути имени не меняет.
        let slashed = PathBuf::from(format!("{}/", scratch.join("site").display()));
        assert_eq!(
            UploadPlan::read(&slashed).unwrap().name,
            OsString::from("site")
        );
    }

    /// Имя с пробелом на конце остаётся с пробелом.
    #[cfg(unix)]
    #[test]
    fn a_plan_keeps_spaces_at_the_edges_of_the_name() {
        let scratch = Scratch::new();
        scratch.file("data /a.txt", "a");
        let plan = UploadPlan::read(&scratch.join("data ")).unwrap();
        assert_eq!(plan.name, OsString::from("data "));
    }

    /// Один файл загружается под своим именем.
    #[test]
    fn a_file_plan_carries_the_file_name_and_size() {
        let scratch = Scratch::new();
        let file = scratch.file("notes.txt", "12345");
        let plan = UploadPlan::read(&file).unwrap();
        assert_eq!(plan.name, OsString::from("notes.txt"));
        assert_eq!(plan.content, Content::File { size: 5 });
        assert_eq!(plan.sizes(), [5]);
    }

    /// Папку без имени пришлось бы высыпать в каталог назначения, поэтому она
    /// отклоняется, причём без обхода.
    #[test]
    fn a_folder_without_a_name_is_refused() {
        let scratch = Scratch::new();
        scratch.file("site/index.html", "hello");
        let error = UploadPlan::read(&scratch.join("site/..")).unwrap_err();
        assert!(
            error.to_string().contains("has no name of its own"),
            "{error}"
        );
        #[cfg(unix)]
        assert!(UploadPlan::read(Path::new("/"))
            .unwrap_err()
            .to_string()
            .contains("has no name of its own"));
    }

    /// Источник, которого нет, назван в отказе.
    #[test]
    fn a_missing_source_is_refused() {
        let missing = Scratch::new().join("nothing");
        let error = UploadPlan::read(&missing).unwrap_err().to_string();
        assert!(
            error.starts_with(&format!("Could not read {}: ", missing.display())),
            "{error}"
        );
    }

    /// Без совпадений ошибки нет; с совпадениями она несёт пути и число.
    #[test]
    fn conflicts_become_the_upload_conflict_error() {
        assert_eq!(Conflicts::default().into_result(), Ok(()));
        let conflicts = Conflicts {
            paths: vec!["/srv/site/index.html".to_string()],
            count: 7,
        };
        assert_eq!(
            conflicts.into_result().unwrap_err(),
            AppError::UploadConflict {
                paths: vec!["/srv/site/index.html".to_string()],
                count: 7,
            }
        );
    }
}
