//! Передача файлов между этим компьютером и сервером: загрузка и скачивание
//! файла или папки.
//!
//! Загрузка папки сначала проверяет, потом пишет. Локальная папка обходится
//! целиком (`local_tree`), каталоги назначения на сервере сверяются через
//! `lstat`, и только после этого уходит первый файл. Папка ложится в
//! подкаталог со своим именем, а не россыпью в каталог назначения, и не пишет
//! через символические ссылки, лежащие на сервере на месте её каталогов
//! (`docs/AUDIT.md`, пункт 1.6).
//!
//! Каждый файл записывается через `remote_write::replace_file`. Загрузка папки
//! не атомарна: при отмене или ошибке уже переданные файлы остаются на
//! сервере.
//!
//! Модуль не знает о Tauri: о ходе передачи он сообщает функции `Report`.

use crate::file_failure::{FileFailure, FileReason};
use crate::remote_write::{
    is_directory, replace_file, write_failure, Expected, Links, NewFileMode, SshRemote, Verify,
    SFTP_NO_SUCH_FILE,
};
use crate::server_files::ServerFiles;
use crate::server_path::{local_name, ServerPath};
use crate::ssh::{ensure_not_cancelled, with_long_work_client};
use crate::storage::Store;
use crate::AppError;
use serde::Serialize;
use ssh2::ErrorCode;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};
use uuid::Uuid;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgress {
    pub transfer_id: String,
    pub direction: String,
    pub path: String,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub completed_files: u64,
    pub total_files: u64,
    pub done: bool,
    pub error: Option<String>,
}

/// Размер части, которой файл читается и передаётся.
const CHUNK_BYTES: usize = 128 * 1024;
/// Сколько путей совпавших файлов показывается в вопросе о замене.
const LISTED_CONFLICTS: usize = 5;
/// Код SFTP «нет такого пути» из протокола новее третьей версии. OpenSSH
/// отвечает `SFTP_NO_SUCH_FILE`, другие серверы могут ответить этим.
const SFTP_NO_SUCH_PATH: i32 = 10;

/// Получатель сообщений о ходе передачи. Команда Tauri превращает их в событие
/// `transfer-progress`, тесты складывают в список.
pub type Report<'a> = &'a dyn Fn(&TransferProgress);

/// Флаг отмены операции, как его отдаёт `SshClient::cancellation_token`.
type Cancellation<'a> = Option<&'a Arc<AtomicBool>>;

/// Счётчики одной передачи и получатель сообщений о ней.
struct Transfer<'a> {
    id: String,
    direction: &'static str,
    /// Что передаётся целиком: путь, выбранный пользователем.
    label: String,
    completed_bytes: u64,
    total_bytes: u64,
    completed_files: u64,
    total_files: u64,
    report: Report<'a>,
}

impl<'a> Transfer<'a> {
    /// Новая передача; объём становится известен в `begin`. Идентификатором
    /// служит идентификатор операции: по нему интерфейс находит в очереди
    /// передачу, к которой относится сообщение. Без операции он свой.
    fn new(
        direction: &'static str,
        label: &str,
        report: Report<'a>,
        operation_id: Option<&str>,
    ) -> Self {
        Self {
            id: operation_id.map_or_else(|| Uuid::new_v4().to_string(), str::to_string),
            direction,
            label: label.to_string(),
            completed_bytes: 0,
            total_bytes: 0,
            completed_files: 0,
            total_files: 0,
            report,
        }
    }

    /// Состояние передачи в виде сообщения для интерфейса.
    fn snapshot(&self, path: &str, done: bool, error: Option<String>) -> TransferProgress {
        TransferProgress {
            transfer_id: self.id.clone(),
            direction: self.direction.to_string(),
            path: path.to_string(),
            completed_bytes: self.completed_bytes,
            total_bytes: self.total_bytes,
            completed_files: self.completed_files,
            total_files: self.total_files,
            done,
            error,
        }
    }

    /// Запоминает объём передачи и сообщает о её начале.
    fn begin(&mut self, total_bytes: u64, total_files: u64) {
        self.total_bytes = total_bytes;
        self.total_files = total_files;
        (self.report)(&self.snapshot(&self.label, false, None));
    }

    /// Учитывает переданную часть файла `current` и сообщает о ней.
    fn advance(&mut self, bytes: u64, current: &str) {
        self.completed_bytes += bytes;
        (self.report)(&self.snapshot(current, false, None));
    }

    /// Учитывает файл, переданный целиком.
    fn file_done(&mut self) {
        self.completed_files += 1;
    }

    /// Сообщает об итоге и возвращает его: последнее сообщение при успехе,
    /// текст ошибки при неудаче. Сообщение об итоге уходит в обоих случаях,
    /// чтобы интерфейс убрал строку передачи.
    fn finish(self, result: Result<(), AppError>) -> Result<TransferProgress, AppError> {
        match result {
            Ok(()) => {
                let done = self.snapshot(&self.label, true, None);
                (self.report)(&done);
                Ok(done)
            }
            Err(error) => {
                (self.report)(&self.snapshot(&self.label, true, Some(error.to_string())));
                Err(error)
            }
        }
    }
}

/// Файл локальной папки: путь относительно папки и размер.
#[derive(Debug, PartialEq, Eq)]
struct LocalFile {
    relative: PathBuf,
    size: u64,
}

/// Содержимое локальной папки, прочитанное одним обходом. Пути относительны,
/// каталог всегда стоит раньше своих подкаталогов.
#[derive(Debug, Default, PartialEq, Eq)]
struct LocalTree {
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
struct UploadPlan {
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
    fn read(source: &Path) -> Result<Self, AppError> {
        let metadata = match fs::metadata(source) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err("The local upload source does not exist".into());
            }
            Err(error) => return Err(format!("Could not inspect upload source: {error}").into()),
        };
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

    /// Сколько байт будет передано.
    fn total_bytes(&self) -> u64 {
        match &self.content {
            Content::File { size } => *size,
            Content::Folder(tree) => tree.files.iter().map(|file| file.size).sum(),
        }
    }

    /// Сколько файлов будет передано.
    fn total_files(&self) -> u64 {
        match &self.content {
            Content::File { .. } => 1,
            Content::Folder(tree) => tree.files.len() as u64,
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
fn local_tree(source: &Path) -> Result<LocalTree, AppError> {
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

/// Что лежит на сервере по пути, если по ссылке не идти.
#[derive(Debug, PartialEq, Eq)]
enum Slot {
    Missing,
    Directory,
    Link,
    /// Обычный или особый файл.
    Other,
}

/// Смотрит на путь через `lstat`. «Нет такого пути» определяется по коду
/// SFTP, а не по тексту ошибки; любая другая ошибка возвращается как есть:
/// по ней нельзя решить, что путь свободен.
fn slot(sftp: &ServerFiles, path: &ServerPath) -> Result<Slot, AppError> {
    match sftp.lstat(path) {
        Ok(stat) => Ok(match stat.perm.map(|perm| perm & 0o170000) {
            Some(0o040000) => Slot::Directory,
            Some(0o120000) => Slot::Link,
            _ => Slot::Other,
        }),
        Err(error)
            if matches!(
                error.code(),
                ErrorCode::SFTP(SFTP_NO_SUCH_FILE) | ErrorCode::SFTP(SFTP_NO_SUCH_PATH)
            ) =>
        {
            Ok(Slot::Missing)
        }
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
    cancellation: Cancellation<'_>,
) -> Result<HashSet<PathBuf>, AppError> {
    let mut existing = HashSet::new();
    let candidates =
        std::iter::once(Path::new("")).chain(tree.directories.iter().map(PathBuf::as_path));
    for relative in candidates {
        ensure_not_cancelled(cancellation)?;
        let parent_exists = relative
            .parent()
            .is_none_or(|parent| existing.contains(parent));
        if !parent_exists {
            continue;
        }
        let path = top.join_local(relative)?;
        match slot(sftp, &path)? {
            Slot::Missing => {}
            Slot::Directory => {
                existing.insert(relative.to_path_buf());
            }
            Slot::Link => return Err(linked_directory(&path).into()),
            Slot::Other => return Err(occupied_directory(&path).into()),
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
        match slot(sftp, destination)? {
            Slot::Missing => Ok(()),
            Slot::Other => {
                self.count += 1;
                if self.paths.len() < LISTED_CONFLICTS {
                    self.paths.push(destination.text().into_owned());
                }
                Ok(())
            }
            Slot::Link => Err(linked_file(destination).into()),
            Slot::Directory => Err(format!(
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

/// Раскрывает `~` в начале локального пути. Остальное используется как есть:
/// пробел на краю имени — часть имени, набранный вручную путь обрезает форма
/// ввода.
fn resolve_local_path(value: &str) -> PathBuf {
    if value == "~" {
        dirs::home_dir().unwrap_or_else(|| PathBuf::from(value))
    } else if let Some(relative) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        dirs::home_dir()
            .map(|home| home.join(relative))
            .unwrap_or_else(|| PathBuf::from(value))
    } else {
        PathBuf::from(value)
    }
}

/// Загружает локальный файл или папку в каталог `remote_directory` сервера.
///
/// Папка ложится в подкаталог со своим именем. Без `overwrite` существующие
/// файлы не заменяются: возвращается ошибка `UploadConflict` со списком
/// путей, и на сервер ничего не пишется. Отказ по любой проверке до начала
/// записи тоже ничего не меняет на сервере; после начала уже переданные файлы
/// остаются, и вызывающий обязан перечитать каталог.
pub fn upload_path(
    store: &Store,
    server_id: &str,
    local_path: &str,
    remote_directory: &str,
    overwrite: bool,
    report: Report<'_>,
    operation_id: Option<&str>,
) -> Result<TransferProgress, AppError> {
    let remote_root = ServerPath::parse(remote_directory)?;
    let plan = UploadPlan::read(&resolve_local_path(local_path))?;
    let mut transfer = Transfer::new("upload", local_path, report, operation_id);
    transfer.begin(plan.total_bytes(), plan.total_files());
    let result = with_long_work_client(store, server_id, operation_id, |client, _| {
        let cancellation = client.cancellation_token();
        let mut remote = SshRemote::new(client)?;
        ensure_not_cancelled(cancellation.as_ref())?;
        upload(
            &mut remote,
            &plan,
            &remote_root,
            overwrite,
            &mut transfer,
            cancellation.as_ref(),
        )
    });
    transfer.finish(result)
}

/// Выполняет план загрузки на открытом соединении: проверки без записи, затем
/// запись.
///
/// Каталог назначения `remote_root` открыл сам пользователь, поэтому он может
/// быть ссылкой. Всё, что создаётся внутри него, по ссылкам не идёт.
fn upload(
    remote: &mut SshRemote<'_>,
    plan: &UploadPlan,
    remote_root: &ServerPath,
    overwrite: bool,
    transfer: &mut Transfer<'_>,
    cancellation: Cancellation<'_>,
) -> Result<(), AppError> {
    let destination = remote_root.join_local(Path::new(&plan.name))?;
    match &plan.content {
        Content::File { .. } => {
            if !overwrite {
                let mut conflicts = Conflicts::default();
                conflicts.check(remote.sftp(), &plan.source, &destination)?;
                conflicts.into_result()?;
            }
            ensure_remote_directory(remote.sftp(), remote_root, Links::Follow)?;
            upload_file(
                remote,
                &plan.source,
                &destination,
                overwrite,
                transfer,
                cancellation,
            )
        }
        Content::Folder(tree) => {
            let existing = existing_directories(remote.sftp(), &destination, tree, cancellation)?;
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
                    ensure_not_cancelled(cancellation)?;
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
                cancellation,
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
fn upload_folder(
    remote: &mut SshRemote<'_>,
    source: &Path,
    tree: &LocalTree,
    top: &ServerPath,
    overwrite: bool,
    transfer: &mut Transfer<'_>,
    cancellation: Cancellation<'_>,
) -> Result<(), AppError> {
    let mut write = || -> Result<(), AppError> {
        ensure_remote_directory(remote.sftp(), top, Links::Refuse)?;
        for directory in &tree.directories {
            ensure_not_cancelled(cancellation)?;
            ensure_remote_directory(remote.sftp(), &top.join_local(directory)?, Links::Refuse)?;
        }
        for file in &tree.files {
            upload_file(
                remote,
                &source.join(&file.relative),
                &top.join_local(&file.relative)?,
                overwrite,
                transfer,
                cancellation,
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
    cancellation: Cancellation<'_>,
) -> Result<(), AppError> {
    ensure_not_cancelled(cancellation)?;
    let mut input = File::open(source)
        .map_err(|error| format!("Could not read {}: {error}", source.display()))?;
    if destination.file_name().is_none() {
        return Err("Choose a remote file destination".into());
    }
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
        &mut |writer| {
            let mut sent = 0u64;
            let mut buffer = vec![0u8; CHUNK_BYTES];
            loop {
                ensure_not_cancelled(cancellation)?;
                let read = input
                    .read(&mut buffer)
                    .map_err(|error| format!("Could not read {}: {error}", source.display()))?;
                if read == 0 {
                    break;
                }
                writer
                    .write_all(&buffer[..read])
                    .map_err(|error| format!("Could not upload {destination}: {error}"))?;
                sent += read as u64;
                transfer.advance(read as u64, &source.to_string_lossy());
            }
            // Размера достаточно, чтобы заметить оборванную загрузку, и серверу
            // не приходится заново читать большой файл.
            Ok(Verify::Size(sent))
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
            Ok(stat) if is_directory(stat.perm) => Ok(()),
            Ok(_) => Err(occupied_directory(path).into()),
            Err(_) => Err(format!("Could not create remote folder {path}: {mkdir_error}").into()),
        },
        Links::Refuse => match slot(sftp, path) {
            Ok(Slot::Directory) => Ok(()),
            Ok(Slot::Link) => Err(linked_directory(path).into()),
            Ok(Slot::Other) => Err(occupied_directory(path).into()),
            Ok(Slot::Missing) | Err(_) => {
                Err(format!("Could not create remote folder {path}: {mkdir_error}").into())
            }
        },
    }
}

/// Куда скачивать.
#[derive(Clone, Debug)]
pub enum Destination {
    /// Путь нового файла: пользователь назвал его сам. Скачиваемая папка
    /// появляется внутри этого пути.
    Exactly(PathBuf),
    /// Каталог, в котором появится запись с именем источника.
    Into(PathBuf),
}

impl Destination {
    /// Назначение из ответа интерфейса.
    pub fn new(path: &str, into_folder: bool) -> Self {
        let path = resolve_local_path(path);
        if into_folder {
            Self::Into(path)
        } else {
            Self::Exactly(path)
        }
    }

    /// Каталог, в котором появится скачанная папка.
    fn folder(&self) -> &Path {
        let (Self::Exactly(path) | Self::Into(path)) = self;
        path
    }

    /// Путь скачанного файла. Имя с сервера становится местным только через
    /// `local_file_name`: в Windows `a:b` ушло бы внутрь файла `a`.
    fn file(&self, source: &ServerPath) -> Result<PathBuf, AppError> {
        match self {
            Self::Exactly(path) => Ok(path.clone()),
            Self::Into(folder) => {
                let name = source.file_name().unwrap_or_default();
                Ok(folder.join(local_file_name(name, source)?))
            }
        }
    }
}

/// Скачивает файл или папку с сервера.
///
/// Существующее назначение не заменяется. Данные пишутся во временный файл или каталог рядом с
/// назначением и переименовываются в конце; при ошибке или отмене всё
/// созданное убирается.
pub fn download_path(
    store: &Store,
    server_id: &str,
    remote_source: &str,
    destination: Destination,
    report: Report<'_>,
    operation_id: Option<&str>,
) -> Result<TransferProgress, AppError> {
    let remote_source = ServerPath::parse(remote_source)?;
    let mut transfer = Transfer::new("download", &remote_source.text(), report, operation_id);
    let result = with_long_work_client(store, server_id, operation_id, |client, _| {
        let cancellation = client.cancellation_token();
        let sftp = client.sftp()?;
        download(
            &sftp,
            &remote_source,
            &destination,
            &mut transfer,
            cancellation.as_ref(),
        )
    });
    transfer.finish(result)
}

/// Временные файлы и каталоги одного скачивания: то, что нужно убрать, если
/// оно не удалось.
#[derive(Default)]
struct Staging {
    /// Каталоги, созданные на пути к назначению, от внешнего к внутреннему.
    created_directories: Vec<PathBuf>,
    file: Option<PathBuf>,
    directory: Option<PathBuf>,
}

impl Staging {
    /// Убирает всё созданное. Ошибки уборки не сообщаются: причина неудачи
    /// скачивания важнее, а каталоги удаляются, только если пусты.
    fn discard(&self) {
        if let Some(file) = &self.file {
            let _ = fs::remove_file(file);
        }
        if let Some(directory) = &self.directory {
            let _ = fs::remove_dir_all(directory);
        }
        for directory in self.created_directories.iter().rev() {
            let _ = fs::remove_dir(directory);
        }
    }
}

/// Скачивает на открытом соединении и убирает за собой при неудаче.
fn download(
    sftp: &ServerFiles,
    remote_source: &ServerPath,
    target: &Destination,
    transfer: &mut Transfer<'_>,
    cancellation: Cancellation<'_>,
) -> Result<(), AppError> {
    let mut staging = Staging::default();
    let result = download_staged(
        sftp,
        remote_source,
        target,
        transfer,
        &mut staging,
        cancellation,
    );
    if result.is_err() {
        staging.discard();
    }
    result
}

/// Скачивание как таковое: всё, что создаёт на диске, записывает в `staging`.
fn download_staged(
    sftp: &ServerFiles,
    remote_source: &ServerPath,
    target: &Destination,
    transfer: &mut Transfer<'_>,
    staging: &mut Staging,
    cancellation: Cancellation<'_>,
) -> Result<(), AppError> {
    ensure_not_cancelled(cancellation)?;
    let stat = sftp
        .stat(remote_source)
        .map_err(|error| format!("Could not inspect remote source: {error}"))?;
    let is_dir = is_directory(stat.perm);
    let (total_bytes, total_files) = remote_totals(sftp, remote_source, is_dir, cancellation)?;
    transfer.begin(total_bytes, total_files);
    if is_dir {
        let local_target = target.folder();
        let name = match remote_source.file_name() {
            Some(name) => local_file_name(name, remote_source)?,
            None => OsString::from("root"),
        };
        let destination = local_target.join(name);
        if destination.exists() {
            return Err(format!(
                "The download destination already exists: {}",
                destination.display()
            )
            .into());
        }
        ensure_local_directory(local_target, &mut staging.created_directories)?;
        let directory = local_target.join(format!(".servmgrbox-download-{}", transfer.id));
        fs::create_dir(&directory)
            .map_err(|error| format!("Could not create download staging directory: {error}"))?;
        staging.directory = Some(directory.clone());
        download_directory(sftp, remote_source, &directory, transfer, cancellation)?;
        fs::rename(&directory, &destination)
            .map_err(|error| format!("Could not finish download: {error}").into())
    } else {
        let local_target = target.file(remote_source)?;
        if local_target.exists() {
            return Err(format!(
                "The download destination already exists: {}",
                local_target.display()
            )
            .into());
        }
        let parent = local_target
            .parent()
            .ok_or_else(|| "The download destination must have a parent folder".to_string())?;
        ensure_local_directory(parent, &mut staging.created_directories)?;
        let file =
            local_target.with_file_name(format!(".servmgrbox-download-{}.part", transfer.id));
        staging.file = Some(file.clone());
        download_file(sftp, remote_source, &file, transfer, cancellation)?;
        fs::rename(&file, &local_target)
            .map_err(|error| format!("Could not finish download: {error}").into())
    }
}

/// Создаёт недостающие локальные каталоги на пути к `path` и записывает
/// созданные в `created`, чтобы убрать их при неудаче.
fn ensure_local_directory(path: &Path, created: &mut Vec<PathBuf>) -> Result<(), AppError> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut current = path;
    loop {
        match fs::metadata(current) {
            Ok(metadata) if metadata.is_dir() => break,
            Ok(_) => {
                return Err(
                    format!("The download parent is not a folder: {}", current.display()).into(),
                );
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(current.to_path_buf());
                current = current.parent().ok_or_else(|| {
                    format!("Could not find a parent folder for {}", path.display())
                })?;
            }
            Err(error) => {
                return Err(format!(
                    "Could not inspect download directory {}: {error}",
                    current.display()
                )
                .into());
            }
        }
    }
    for directory in missing.iter().rev() {
        fs::create_dir(directory)
            .map_err(|error| format!("Could not create download directory: {error}"))?;
        created.push(directory.clone());
    }
    Ok(())
}

/// Считает байты и файлы источника на сервере, чтобы показать ход скачивания.
fn remote_totals(
    sftp: &ServerFiles,
    path: &ServerPath,
    is_dir: bool,
    cancellation: Cancellation<'_>,
) -> Result<(u64, u64), AppError> {
    ensure_not_cancelled(cancellation)?;
    if !is_dir {
        return Ok((
            sftp.stat(path)
                .map_err(|error| error.to_string())?
                .size
                .unwrap_or(0),
            1,
        ));
    }
    let mut total = (0, 0);
    for (child, stat) in sftp
        .read_folder(path)
        .map_err(|error| AppError::from(FileFailure::from_sftp(&error, path)))?
    {
        ensure_not_cancelled(cancellation)?;
        let child_totals = remote_totals(sftp, &child, is_directory(stat.perm), cancellation)?;
        total.0 += child_totals.0;
        total.1 += child_totals.1;
    }
    Ok(total)
}

/// Скачивает каталог сервера в существующий локальный каталог, рекурсивно.
fn download_directory(
    sftp: &ServerFiles,
    source: &ServerPath,
    local_root: &Path,
    transfer: &mut Transfer<'_>,
    cancellation: Cancellation<'_>,
) -> Result<(), AppError> {
    ensure_not_cancelled(cancellation)?;
    for (remote, stat) in sftp
        .read_folder(source)
        .map_err(|error| AppError::from(FileFailure::from_sftp(&error, source)))?
    {
        ensure_not_cancelled(cancellation)?;
        let name = remote.file_name().unwrap_or_default();
        let local = local_root.join(local_file_name(name, &remote)?);
        if is_directory(stat.perm) {
            fs::create_dir_all(&local)
                .map_err(|error| format!("Could not create {}: {error}", local.display()))?;
            download_directory(sftp, &remote, &local, transfer, cancellation)?;
        } else {
            download_file(sftp, &remote, &local, transfer, cancellation)?;
        }
    }
    Ok(())
}

/// Имя скачанной записи на этом компьютере. Отказ, если система такого имени не
/// создаст: переименовать молча значило бы отдать не то, что просили.
fn local_file_name(name: &[u8], path: &ServerPath) -> Result<OsString, AppError> {
    local_name(name).ok_or_else(|| FileFailure::new(FileReason::UnsupportedName, path).into())
}

/// Скачивает один файл в новый локальный файл. Существующий файл не
/// заменяется: `create_new` отказывает.
fn download_file(
    sftp: &ServerFiles,
    source: &ServerPath,
    destination: &Path,
    transfer: &mut Transfer<'_>,
    cancellation: Cancellation<'_>,
) -> Result<(), AppError> {
    ensure_not_cancelled(cancellation)?;
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    let mut input = sftp
        .open(source)
        .map_err(|error| format!("Could not read {}: {error}", source))?;
    let mut output = File::options()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|error| format!("Could not create {}: {error}", destination.display()))?;
    let mut buffer = vec![0u8; CHUNK_BYTES];
    loop {
        ensure_not_cancelled(cancellation)?;
        let read = input
            .read(&mut buffer)
            .map_err(|error| format!("Could not read {}: {error}", source))?;
        if read == 0 {
            break;
        }
        output
            .write_all(&buffer[..read])
            .map_err(|error| format!("Could not write {}: {error}", destination.display()))?;
        transfer.advance(read as u64, &source.text());
    }
    ensure_not_cancelled(cancellation)?;
    transfer.file_done();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Временный каталог теста; удаляется, когда тест закончился. Имя короткое:
    /// путь к сокету в нём должен уложиться в предел для `sockaddr_un`.
    pub(super) struct Scratch(PathBuf);

    impl Scratch {
        /// Создаёт новый пустой каталог.
        pub(super) fn new() -> Self {
            let id = Uuid::new_v4().simple().to_string();
            let path = std::env::temp_dir().join(format!("sbx-{}", &id[..12]));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// Путь внутри каталога.
        pub(super) fn join(&self, relative: &str) -> PathBuf {
            self.0.join(relative)
        }

        /// Создаёт файл вместе с каталогами на пути к нему.
        pub(super) fn file(&self, relative: &str, content: &str) -> PathBuf {
            let path = self.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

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
        assert_eq!((plan.total_bytes(), plan.total_files()), (5, 1));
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
        assert_eq!((plan.total_bytes(), plan.total_files()), (7, 2));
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
        assert_eq!((plan.total_bytes(), plan.total_files()), (5, 1));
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

    /// Источник, которого нет, отклоняется понятным сообщением.
    #[test]
    fn a_missing_source_is_refused() {
        let scratch = Scratch::new();
        assert_eq!(
            UploadPlan::read(&scratch.join("nothing")),
            Err(AppError::from("The local upload source does not exist"))
        );
    }

    /// Локальный путь не обрезается; `~` раскрывается в домашний каталог.
    #[test]
    fn a_local_path_is_used_as_given() {
        assert_eq!(
            resolve_local_path("/tmp/data "),
            PathBuf::from("/tmp/data ")
        );
        assert_eq!(
            resolve_local_path(" /tmp/data"),
            PathBuf::from(" /tmp/data")
        );
        if let Some(home) = dirs::home_dir() {
            assert_eq!(resolve_local_path("~"), home);
            assert_eq!(resolve_local_path("~/notes "), home.join("notes "));
        }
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

    /// Сообщения передачи несут идентификатор операции: по нему интерфейс
    /// находит её в очереди. Без операции идентификатор свой и непустой.
    #[test]
    fn a_transfer_is_known_by_the_id_of_its_operation() {
        let seen = RefCell::new(Vec::new());
        let report = |progress: &TransferProgress| seen.borrow_mut().push(progress.clone());
        let mut queued = Transfer::new("upload", "a.txt", &report, Some("operation-7"));
        queued.begin(10, 1);
        let mut alone = Transfer::new("upload", "b.txt", &report, None);
        alone.begin(10, 1);

        let ids: Vec<String> = seen
            .borrow()
            .iter()
            .map(|progress| progress.transfer_id.clone())
            .collect();
        assert_eq!(ids[0], "operation-7");
        assert!(!ids[1].is_empty() && ids[1] != "operation-7");
    }

    /// Передача сообщает о начале, о каждой части и об итоге, с одним и тем же
    /// идентификатором.
    #[test]
    fn a_transfer_reports_its_start_progress_and_end() {
        let seen = RefCell::new(Vec::new());
        let report = |progress: &TransferProgress| seen.borrow_mut().push(progress.clone());
        let mut transfer = Transfer::new("upload", "/home/me/site", &report, None);
        transfer.begin(10, 2);
        transfer.advance(4, "/home/me/site/a");
        transfer.file_done();
        let done = transfer.finish(Ok(())).unwrap();
        let seen = seen.into_inner();
        assert_eq!(seen.len(), 3);
        assert!(seen
            .iter()
            .all(|progress| progress.transfer_id == done.transfer_id));
        assert_eq!(
            (seen[0].total_bytes, seen[0].total_files, seen[0].done),
            (10, 2, false)
        );
        assert_eq!(seen[1].path, "/home/me/site/a");
        assert_eq!((seen[1].completed_bytes, seen[1].done), (4, false));
        assert_eq!(
            (done.completed_files, done.done, done.path.as_str()),
            (1, true, "/home/me/site")
        );
    }

    /// Неудача тоже завершает передачу сообщением, и текст ошибки в нём есть.
    #[test]
    fn a_failed_transfer_reports_the_error() {
        let seen = RefCell::new(Vec::new());
        let report = |progress: &TransferProgress| seen.borrow_mut().push(progress.clone());
        let transfer = Transfer::new("download", "/srv/a", &report, None);
        assert_eq!(
            transfer.finish(Err("boom".into())).unwrap_err(),
            AppError::from("boom")
        );
        let seen = seen.into_inner();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].done);
        assert_eq!(seen[0].error.as_deref(), Some("boom"));
    }
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::tests::Scratch;
    use super::*;
    use crate::remote_write::live_tests::{connect, sh, workspace};
    use crate::ssh::SshClient;
    use std::cell::RefCell;

    /// Загружает `source` в каталог сервера так же, как команда `upload_path`,
    /// только на уже открытом соединении. Возвращает итог и последнее
    /// сообщение о ходе передачи.
    fn send(
        client: &mut SshClient,
        source: &Path,
        remote_root: &str,
        overwrite: bool,
    ) -> (Result<(), AppError>, TransferProgress) {
        let seen = RefCell::new(Vec::new());
        let report = |progress: &TransferProgress| seen.borrow_mut().push(progress.clone());
        let plan = UploadPlan::read(source).unwrap();
        let mut transfer = Transfer::new("upload", &source.to_string_lossy(), &report, None);
        transfer.begin(plan.total_bytes(), plan.total_files());
        let mut remote = SshRemote::new(client).unwrap();
        let result = upload(
            &mut remote,
            &plan,
            &ServerPath::parse(remote_root).unwrap(),
            overwrite,
            &mut transfer,
            None,
        );
        let _ = transfer.finish(result.clone());
        let last = seen.into_inner().pop().unwrap();
        (result, last)
    }

    /// Всё, что лежит в каталоге сервера: тип и путь относительно него.
    fn listing(client: &mut SshClient, dir: &str) -> String {
        sh(
            client,
            &format!("cd '{dir}' && find . -mindepth 1 | sort | while IFS= read -r p; do if [ -L \"$p\" ]; then echo \"l $p\"; elif [ -d \"$p\" ]; then echo \"d $p\"; else echo \"f $p\"; fi; done"),
        )
    }

    /// Папка ложится в подкаталог со своим именем, а не россыпью в каталог
    /// назначения (пункт 1.6 аудита).
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_folder_is_uploaded_into_a_subfolder_of_its_own() {
        let mut client = connect();
        let dir = workspace(&mut client, "upload-folder-new");
        sh(&mut client, &format!("echo outer > '{dir}/index.html'"));
        let scratch = Scratch::new();
        scratch.file("site/index.html", "hello");
        scratch.file("site/css/a.css", "ab");
        fs::create_dir_all(scratch.join("site/empty")).unwrap();

        let (result, last) = send(&mut client, &scratch.join("site"), &dir, false);

        assert_eq!(result, Ok(()));
        assert_eq!(
            listing(&mut client, &dir),
            "f ./index.html\nd ./site\nd ./site/css\nf ./site/css/a.css\nd ./site/empty\nf ./site/index.html"
        );
        assert_eq!(sh(&mut client, &format!("cat '{dir}/index.html'")), "outer");
        assert_eq!(
            sh(&mut client, &format!("cat '{dir}/site/index.html'")),
            "hello"
        );
        assert_eq!((last.completed_files, last.total_files), (2, 2));
        assert_eq!((last.completed_bytes, last.total_bytes), (7, 7));
        assert!(last.done && last.error.is_none());
    }

    /// Если каталог с таким именем уже есть, совпадающий файл назван в вопросе
    /// о замене, и до согласия на сервер ничего не пишется. С согласием файл
    /// заменяется, а соседи каталога назначения остаются.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_folder_merges_into_an_existing_one_only_after_consent() {
        let mut client = connect();
        let dir = workspace(&mut client, "upload-folder-merge");
        sh(
            &mut client,
            &format!("mkdir '{dir}/site' && echo old > '{dir}/site/index.html' && echo outer > '{dir}/index.html' && echo other > '{dir}/site/keep.txt'"),
        );
        let scratch = Scratch::new();
        scratch.file("site/index.html", "new");
        scratch.file("site/about.html", "about");

        let (refused, _) = send(&mut client, &scratch.join("site"), &dir, false);

        assert_eq!(
            refused.unwrap_err(),
            AppError::UploadConflict {
                paths: vec![format!("{dir}/site/index.html")],
                count: 1,
            }
        );
        assert_eq!(
            sh(&mut client, &format!("cat '{dir}/site/index.html'")),
            "old"
        );
        assert_eq!(
            listing(&mut client, &dir),
            "f ./index.html\nd ./site\nf ./site/index.html\nf ./site/keep.txt"
        );

        let (replaced, last) = send(&mut client, &scratch.join("site"), &dir, true);

        assert_eq!(replaced, Ok(()));
        assert_eq!(
            sh(&mut client, &format!("cat '{dir}/site/index.html'")),
            "new"
        );
        assert_eq!(
            sh(&mut client, &format!("cat '{dir}/site/about.html'")),
            "about"
        );
        assert_eq!(
            sh(&mut client, &format!("cat '{dir}/site/keep.txt'")),
            "other"
        );
        assert_eq!(sh(&mut client, &format!("cat '{dir}/index.html'")), "outer");
        assert_eq!((last.completed_files, last.total_files), (2, 2));
    }

    /// Ссылка на месте подкаталога отклоняет загрузку до первого файла: ни в
    /// цель ссылки, ни в саму папку ничего не попадает.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_link_in_place_of_a_subfolder_refuses_the_upload() {
        let mut client = connect();
        let dir = workspace(&mut client, "upload-folder-link");
        sh(
            &mut client,
            &format!(
                "mkdir '{dir}/site' '{dir}/storage' && ln -s '{dir}/storage' '{dir}/site/uploads'"
            ),
        );
        let scratch = Scratch::new();
        scratch.file("site/uploads/a.txt", "a");
        scratch.file("site/z.txt", "z");

        for overwrite in [false, true] {
            let (result, _) = send(&mut client, &scratch.join("site"), &dir, overwrite);
            let error = result.unwrap_err();
            assert!(
                error.to_string().contains(&format!(
                    "{dir}/site/uploads is a symbolic link on the server"
                )),
                "{error}"
            );
            assert_eq!(
                listing(&mut client, &dir),
                "d ./site\nl ./site/uploads\nd ./storage"
            );
        }
    }

    /// Ссылка на месте самой папки тоже отклоняет загрузку: косая черта в
    /// конце пути не должна провести проверку сквозь ссылку.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_link_in_place_of_the_folder_itself_refuses_the_upload() {
        let mut client = connect();
        let dir = workspace(&mut client, "upload-folder-toplink");
        sh(
            &mut client,
            &format!("mkdir '{dir}/storage' && ln -s '{dir}/storage' '{dir}/site'"),
        );
        let scratch = Scratch::new();
        scratch.file("site/a.txt", "a");

        let (result, _) = send(&mut client, &scratch.join("site"), &dir, true);

        let error = result.unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("{dir}/site is a symbolic link on the server")),
            "{error}"
        );
        assert_eq!(listing(&mut client, &dir), "l ./site\nd ./storage");
    }

    /// Файл на месте папки остаётся как был, загрузка отклоняется.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_file_in_place_of_the_folder_refuses_the_upload() {
        let mut client = connect();
        let dir = workspace(&mut client, "upload-folder-file");
        sh(&mut client, &format!("echo precious > '{dir}/site'"));
        let scratch = Scratch::new();
        scratch.file("site/a.txt", "a");

        let (result, _) = send(&mut client, &scratch.join("site"), &dir, true);

        let error = result.unwrap_err();
        assert!(
            error.to_string().contains(&format!(
                "{dir}/site already exists on the server and is not a folder"
            )),
            "{error}"
        );
        assert_eq!(sh(&mut client, &format!("cat '{dir}/site'")), "precious");
    }

    /// Ссылка, подложенная уже после проверки, останавливает загрузку на этом
    /// каталоге: в цель ссылки ничего не пишется, а сообщение говорит, что
    /// переданное осталось на сервере.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_link_planted_after_the_check_stops_the_upload() {
        let mut client = connect();
        let dir = workspace(&mut client, "upload-folder-late-link");
        sh(
            &mut client,
            &format!(
                "mkdir '{dir}/site' '{dir}/storage' && ln -s '{dir}/storage' '{dir}/site/uploads'"
            ),
        );
        let scratch = Scratch::new();
        scratch.file("site/uploads/a.txt", "a");
        let source = scratch.join("site");
        let tree = local_tree(&source).unwrap();
        let report = |_: &TransferProgress| {};
        let mut transfer = Transfer::new("upload", "site", &report, None);
        let mut remote = SshRemote::new(&mut client).unwrap();

        // Ступень записи вызывается напрямую, как если бы проверка прошла до
        // появления ссылки.
        let result = upload_folder(
            &mut remote,
            &source,
            &tree,
            &ServerPath::parse(&format!("{dir}/site")).unwrap(),
            true,
            &mut transfer,
            None,
        );

        let error = result.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("is a symbolic link on the server"),
            "{error}"
        );
        assert!(error.to_string().contains("stays on the server"), "{error}");
        assert_eq!(
            listing(&mut client, &dir),
            "d ./site\nl ./site/uploads\nd ./storage"
        );
    }

    /// Ссылка на локальный файл приходит на сервер обычным файлом, и счёт
    /// файлов сходится.
    #[cfg(unix)]
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_local_link_to_a_file_arrives_as_a_file() {
        let mut client = connect();
        let dir = workspace(&mut client, "upload-folder-local-link");
        let scratch = Scratch::new();
        let outside = scratch.file("outside.txt", "linked content");
        scratch.file("site/plain.txt", "plain");
        std::os::unix::fs::symlink(&outside, scratch.join("site/link.txt")).unwrap();

        let (result, last) = send(&mut client, &scratch.join("site"), &dir, false);

        assert_eq!(result, Ok(()));
        assert_eq!(
            listing(&mut client, &dir),
            "d ./site\nf ./site/link.txt\nf ./site/plain.txt"
        );
        assert_eq!(
            sh(&mut client, &format!("cat '{dir}/site/link.txt'")),
            "linked content"
        );
        assert_eq!((last.completed_files, last.total_files), (2, 2));
    }

    /// Один файл загружается под своим именем; без согласия существующий файл
    /// не заменяется, а каталог на его месте отклоняет загрузку.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_single_file_is_uploaded_under_its_own_name() {
        let mut client = connect();
        let dir = workspace(&mut client, "upload-file");
        let scratch = Scratch::new();
        let file = scratch.file("notes .txt", "first");

        assert_eq!(send(&mut client, &file, &dir, false).0, Ok(()));
        assert_eq!(sh(&mut client, &format!("cat '{dir}/notes .txt'")), "first");

        fs::write(&file, "second").unwrap();
        let conflict = send(&mut client, &file, &dir, false).0.unwrap_err();
        assert!(
            matches!(conflict, AppError::UploadConflict { .. }),
            "{conflict}"
        );
        assert_eq!(sh(&mut client, &format!("cat '{dir}/notes .txt'")), "first");

        assert_eq!(send(&mut client, &file, &dir, true).0, Ok(()));
        assert_eq!(
            sh(&mut client, &format!("cat '{dir}/notes .txt'")),
            "second"
        );

        sh(&mut client, &format!("mkdir '{dir}/taken'"));
        let taken = scratch.file("taken", "x");
        let error = send(&mut client, &taken, &dir, false).0.unwrap_err();
        assert!(
            error.to_string().contains("is a folder on the server"),
            "{error}"
        );
    }

    /// Скачивает `source` так же, как команда `download_path`, на уже открытом
    /// соединении.
    fn fetch(
        client: &mut SshClient,
        source: &str,
        target: Destination,
    ) -> Result<TransferProgress, AppError> {
        let report = |_: &TransferProgress| {};
        let mut transfer = Transfer::new("download", source, &report, None);
        let sftp = client.sftp().unwrap();
        let result = download(
            &sftp,
            &ServerPath::parse(source).unwrap(),
            &target,
            &mut transfer,
            None,
        );
        transfer.finish(result)
    }

    /// Имя скачанного файла строится из имени на сервере, и то, которого система
    /// не создаст, — отказ, а не другой файл.
    #[test]
    fn a_downloaded_file_keeps_its_name_or_is_refused() {
        let folder = PathBuf::from("dl");
        let into = Destination::Into(folder.clone());
        let path = |text: &str| ServerPath::parse(text).unwrap();
        assert_eq!(into.file(&path("/srv/a.txt")), Ok(folder.join("a.txt")));
        assert!(into.file(&path("/")).is_err());
        for name in ["a:b", "report.", "nul"] {
            let target = into.file(&path(&format!("/srv/{name}")));
            assert_eq!(target.is_err(), cfg!(windows), "{name}");
        }
        // Имя, которое пользователь выбрал сам, не меняется.
        let exact = Destination::Exactly(folder.join("mine"));
        assert_eq!(exact.file(&path("/srv/a:b")), Ok(folder.join("mine")));
    }

    /// Имена всего, что лежит в локальном каталоге, по порядку.
    fn local_names(path: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    }

    /// Папка скачивается в подкаталог со своим именем, файл — в названный
    /// путь; временных файлов после успеха не остаётся.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_folder_and_a_file_are_downloaded() {
        let mut client = connect();
        let dir = workspace(&mut client, "download");
        sh(
            &mut client,
            &format!("mkdir -p '{dir}/src/sub' && printf alpha > '{dir}/src/a.txt' && printf beta > '{dir}/src/sub/b.txt'"),
        );
        let scratch = Scratch::new();

        let folder = fetch(
            &mut client,
            &format!("{dir}/src"),
            Destination::Into(scratch.join("into")),
        )
        .unwrap();

        assert_eq!((folder.completed_files, folder.total_files), (2, 2));
        assert_eq!((folder.completed_bytes, folder.total_bytes), (9, 9));
        assert_eq!(local_names(&scratch.join("into")), ["src"]);
        assert_eq!(
            fs::read_to_string(scratch.join("into/src/a.txt")).unwrap(),
            "alpha"
        );
        assert_eq!(
            fs::read_to_string(scratch.join("into/src/sub/b.txt")).unwrap(),
            "beta"
        );

        let file = fetch(
            &mut client,
            &format!("{dir}/src/a.txt"),
            Destination::Exactly(scratch.join("files/one.txt")),
        )
        .unwrap();

        assert_eq!((file.completed_files, file.completed_bytes), (1, 5));
        assert_eq!(local_names(&scratch.join("files")), ["one.txt"]);
        assert_eq!(
            fs::read_to_string(scratch.join("files/one.txt")).unwrap(),
            "alpha"
        );

        // Файл среди нескольких записей появляется в папке под своим именем.
        fetch(
            &mut client,
            &format!("{dir}/src/a.txt"),
            Destination::Into(scratch.join("files")),
        )
        .unwrap();
        assert_eq!(local_names(&scratch.join("files")), ["a.txt", "one.txt"]);
    }

    /// Существующее назначение не заменяется, а отменённое скачивание убирает
    /// за собой временный каталог и каталоги, которые успело создать.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_failed_download_leaves_nothing_behind() {
        let mut client = connect();
        let dir = workspace(&mut client, "download-failed");
        sh(
            &mut client,
            &format!("mkdir '{dir}/src' && printf alpha > '{dir}/src/a.txt' && printf beta > '{dir}/src/b.txt'"),
        );
        let scratch = Scratch::new();
        let existing = scratch.file("mine.txt", "mine");

        let refused = fetch(
            &mut client,
            &format!("{dir}/src/a.txt"),
            Destination::Exactly(existing.clone()),
        )
        .unwrap_err();

        assert!(refused.to_string().contains("already exists"), "{refused}");
        assert_eq!(fs::read_to_string(&existing).unwrap(), "mine");

        // Отмена приходит после первой переданной части: к этому времени
        // каталоги назначения и временный каталог уже созданы.
        let cancelled = Arc::new(AtomicBool::new(false));
        let report = |progress: &TransferProgress| {
            if progress.completed_bytes > 0 {
                cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        };
        let mut transfer = Transfer::new("download", "src", &report, None);
        let sftp = client.sftp().unwrap();
        let result = download(
            &sftp,
            &ServerPath::parse(&format!("{dir}/src")).unwrap(),
            &Destination::Into(scratch.join("new/deep")),
            &mut transfer,
            Some(&cancelled),
        );

        assert_eq!(result, Err(AppError::CANCELLED));
        assert_eq!(local_names(&scratch.join("")), ["mine.txt"]);
    }
}
