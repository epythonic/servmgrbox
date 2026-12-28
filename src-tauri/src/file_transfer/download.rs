//! Скачивание файла или папки с сервера.
//!
//! Сначала источник обходится целиком и складывается в план; то, чего скачать
//! нельзя, названо до первой записи на этом компьютере. Данные пишутся рядом с
//! назначением под временным именем и получают своё в самом конце: под
//! настоящим именем лежит либо всё, либо ничего. Существующее назначение не
//! заменяется.

use super::{Report, Transfer};
use crate::file_failure::{FileFailure, FileReason};
use crate::local_path::expand_home;
use crate::server_files::{EntryKind, ServerFiles};
use crate::server_path::{local_name, ServerPath};
use crate::ssh::{with_long_work_client, Cancellation};
use crate::storage::Store;
use crate::AppError;
use ssh2::FileStat;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

/// Имя, под которым скачивается корень сервера: своего у него нет.
const ROOT_NAME: &str = "root";

/// Куда скачивать.
#[derive(Clone, Debug)]
pub(crate) enum Destination {
    /// Путь нового файла: пользователь назвал его сам. Скачиваемая папка
    /// появляется внутри этого пути.
    Exactly(PathBuf),
    /// Каталог, в котором появится запись с именем источника.
    Into(PathBuf),
}

impl Destination {
    /// Назначение из ответа интерфейса.
    pub(crate) fn new(path: &str, into_folder: bool) -> Self {
        let path = expand_home(path);
        if into_folder {
            Self::Into(path)
        } else {
            Self::Exactly(path)
        }
    }

    /// Путь, который займёт скачанное, и папка, в которой он лежит.
    fn place(&self, source: &ServerPath, kind: EntryKind) -> Result<(PathBuf, PathBuf), AppError> {
        let folder = match self {
            Self::Exactly(path) if kind != EntryKind::Directory => {
                let folder = path
                    .parent()
                    .ok_or("The download destination must have a parent folder")?;
                return Ok((path.clone(), folder.to_path_buf()));
            }
            Self::Exactly(folder) | Self::Into(folder) => folder,
        };
        let name = match source.file_name() {
            Some(_) => name_here(source)?,
            None => ROOT_NAME.into(),
        };
        Ok((folder.join(name), folder.clone()))
    }
}

/// Имя записи сервера на этом компьютере. Отказ, если система такого имени не
/// создаст: в Windows `a:b` ушло бы внутрь файла `a`, а переименовать молча
/// значило бы отдать не то, что просили.
fn name_here(entry: &ServerPath) -> Result<OsString, AppError> {
    entry
        .file_name()
        .and_then(local_name)
        .ok_or_else(|| FileFailure::new(FileReason::UnsupportedName, entry).into())
}

/// Файл сервера и место, куда он ляжет.
#[derive(Debug, PartialEq, Eq)]
struct PlannedFile {
    source: ServerPath,
    target: PathBuf,
    size: u64,
}

/// Что скачивается: папки, каждая раньше своих подпапок, и файлы.
#[derive(Debug, Default)]
struct Plan {
    folders: Vec<PathBuf>,
    files: Vec<PlannedFile>,
}

impl Plan {
    /// Составляет план того, что лежит по пути `source` с видом и размером из
    /// `stat`; на этом компьютере оно окажется по пути `top`. Папка обходится до
    /// самого дна. Ошибка называет запись, из-за которой скачать всё не выйдет.
    fn read(
        sftp: &ServerFiles,
        source: &ServerPath,
        stat: &FileStat,
        top: &Path,
        cancellation: &Cancellation,
    ) -> Result<Self, AppError> {
        let mut plan = Self::default();
        let mut unread = Vec::new();
        plan.add(source.clone(), stat, top.to_path_buf(), &mut unread)?;
        while let Some((folder, target)) = unread.pop() {
            let entries = sftp
                .read_folder(&folder)
                .map_err(|error| FileFailure::from_sftp(&error, &folder))?;
            for (entry, stat) in entries {
                cancellation.check()?;
                let place = target.join(name_here(&entry)?);
                let stat = if EntryKind::of(&stat) == EntryKind::Symlink {
                    linked_file(sftp, &entry)?
                } else {
                    stat
                };
                plan.add(entry, &stat, place, &mut unread)?;
            }
        }
        Ok(plan)
    }

    /// Заносит запись в план, а папку ещё и в список тех, что предстоит прочитать.
    fn add(
        &mut self,
        source: ServerPath,
        stat: &FileStat,
        target: PathBuf,
        unread: &mut Vec<(ServerPath, PathBuf)>,
    ) -> Result<(), AppError> {
        match EntryKind::of(stat) {
            EntryKind::Directory => {
                self.folders.push(target.clone());
                unread.push((source, target));
            }
            EntryKind::File => self.files.push(PlannedFile {
                source,
                target,
                size: stat.size.unwrap_or(0),
            }),
            // Чтение из канала без писателя не кончилось бы никогда.
            EntryKind::Symlink | EntryKind::Other => {
                return Err(format!(
                    "{source} is not a regular file or a folder (it is a socket, a pipe or a device), so nothing was downloaded."
                )
                .into())
            }
        }
        Ok(())
    }
}

/// Свойства файла, на который ведёт ссылка внутри скачиваемой папки. Ссылка на
/// папку — отказ, как и при загрузке: она может вести наверх, и обход не
/// кончился бы.
fn linked_file(sftp: &ServerFiles, link: &ServerPath) -> Result<FileStat, AppError> {
    let stat = sftp.stat(link).map_err(|error| {
        format!("{link} is a link that could not be followed ({error}), so nothing was downloaded.")
    })?;
    if EntryKind::of(&stat) == EntryKind::Directory {
        return Err(format!(
            "{link} is a link to a folder. Folder downloads do not follow such links, so nothing was downloaded."
        )
        .into());
    }
    Ok(stat)
}

/// Созданное на этом компьютере, пока скачивание не закончено. Что не дошло до
/// `publish`, убирается само: при ошибке, отмене и панике.
struct Staging {
    /// Временный файл или каталог.
    path: PathBuf,
    /// Каталоги, созданные на пути к нему, от внешнего к внутреннему.
    folders: Vec<PathBuf>,
}

impl Staging {
    /// Создаёт недостающие каталоги до `folder`; скачанное ляжет в него под
    /// именем `name`.
    fn new(folder: &Path, name: &str) -> Result<Self, AppError> {
        let mut staging = Self {
            path: folder.join(name),
            folders: Vec::new(),
        };
        let missing: Vec<&Path> = folder
            .ancestors()
            .take_while(|path| !path.as_os_str().is_empty() && !path.exists())
            .collect();
        for path in missing.into_iter().rev() {
            create_folder(path)?;
            staging.folders.push(path.to_path_buf());
        }
        Ok(staging)
    }

    /// Даёт скачанному его настоящее имя. Место проверяется ещё раз: пока шла
    /// передача, его могли занять, а переименование заменило бы файл молча.
    fn publish(mut self, target: &Path) -> Result<(), AppError> {
        ensure_vacant(target)?;
        fs::rename(&self.path, target)
            .map_err(|error| format!("Could not create {}: {error}", target.display()))?;
        self.folders.clear();
        Ok(())
    }
}

impl Drop for Staging {
    /// Ошибки уборки не сообщаются: причина неудачи скачивания важнее. Каталоги
    /// на пути удаляются, только если пусты.
    fn drop(&mut self) {
        if fs::remove_file(&self.path).is_err() {
            let _ = fs::remove_dir_all(&self.path);
        }
        for folder in self.folders.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
    }
}

/// Создаёт один каталог на этом компьютере.
fn create_folder(path: &Path) -> Result<(), AppError> {
    fs::create_dir(path)
        .map_err(|error| format!("Could not create {}: {error}", path.display()).into())
}

/// Отказ, если по пути что-то есть. Ссылка в никуда тоже занимает имя.
fn ensure_vacant(path: &Path) -> Result<(), AppError> {
    if fs::symlink_metadata(path).is_ok() {
        return Err(format!(
            "The download destination already exists: {}",
            path.display()
        )
        .into());
    }
    Ok(())
}

/// Скачивает файл или папку с сервера.
///
/// Существующее назначение не заменяется. При ошибке или отмене всё созданное
/// на этом компьютере убирается; на сервере ничего не меняется.
pub(crate) fn download_path(
    store: &Store,
    server_id: &str,
    source: &str,
    destination: &Destination,
    report: Report<'_>,
    operation_id: Option<&str>,
) -> Result<(), AppError> {
    let source = ServerPath::parse(source)?;
    let mut transfer = Transfer::new(report, operation_id);
    let result = with_long_work_client(store, server_id, operation_id, |client, _| {
        transfer.cancellation = client.cancellation_token();
        download(&client.sftp()?, &source, destination, &mut transfer)
    });
    transfer.finish();
    result
}

/// Скачивает на открытом соединении. Сам источник может быть ссылкой: его выбрал
/// пользователь.
pub(super) fn download(
    sftp: &ServerFiles,
    source: &ServerPath,
    destination: &Destination,
    transfer: &mut Transfer<'_>,
) -> Result<(), AppError> {
    transfer.check()?;
    let stat = sftp
        .stat(source)
        .map_err(|error| FileFailure::from_sftp(&error, source))?;
    let (target, folder) = destination.place(source, EntryKind::of(&stat))?;
    // Обход большой папки долог, и занятое место лучше назвать до него.
    ensure_vacant(&target)?;
    let name = format!(".servmgrbox-download-{}", transfer.progress.transfer_id);
    let plan = Plan::read(
        sftp,
        source,
        &stat,
        &folder.join(&name),
        &transfer.cancellation,
    )?;
    transfer.begin(plan.files.iter().map(|file| file.size));

    let staging = Staging::new(&folder, &name)?;
    for path in &plan.folders {
        transfer.check()?;
        create_folder(path)?;
    }
    for file in &plan.files {
        download_file(sftp, file, transfer)?;
    }
    transfer.check()?;
    staging.publish(&target)
}

/// Скачивает один файл плана в новый локальный файл.
fn download_file(
    sftp: &ServerFiles,
    file: &PlannedFile,
    transfer: &mut Transfer<'_>,
) -> Result<(), AppError> {
    transfer.check()?;
    let mut remote = sftp
        .open(&file.source)
        .map_err(|error| FileFailure::from_sftp(&error, &file.source))?;
    let target_name = file.target.display();
    let mut local = File::create_new(&file.target)
        .map_err(|error| format!("Could not create {target_name}: {error}"))?;
    transfer.copy((&mut remote, &file.source), (&mut local, &target_name))?;
    transfer.file_done();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_transfer::tests::Scratch;

    /// Свойства записи с этим режимом.
    fn stat(perm: u32) -> FileStat {
        FileStat {
            size: Some(5),
            uid: None,
            gid: None,
            perm: Some(perm),
            atime: None,
            mtime: None,
        }
    }

    /// Файл ложится в названный путь или в папку под именем с сервера, папка —
    /// всегда внутрь; имя, которого система не создаст, — отказ, а не другой файл.
    #[test]
    fn the_place_of_a_download_is_named_by_the_user_or_by_the_server() {
        let folder = PathBuf::from("dl");
        let into = Destination::Into(folder.clone());
        let exact = Destination::Exactly(folder.join("mine"));
        let place = |destination: &Destination, source: &str, kind| {
            destination
                .place(&ServerPath::parse(source).unwrap(), kind)
                .map(|(target, _)| target)
        };
        let (file, directory) = (EntryKind::File, EntryKind::Directory);
        assert_eq!(place(&into, "/srv/a.txt", file), Ok(folder.join("a.txt")));
        assert_eq!(place(&into, "/srv/www", directory), Ok(folder.join("www")));
        assert_eq!(place(&into, "/", directory), Ok(folder.join("root")));
        assert_eq!(
            place(&exact, "/srv/www", directory),
            Ok(folder.join("mine").join("www"))
        );
        for name in ["a:b", "report.", "nul"] {
            let target = place(&into, &format!("/srv/{name}"), file);
            assert_eq!(target.is_err(), cfg!(windows), "{name}");
        }
        // Имя, которое пользователь выбрал сам, не меняется.
        assert_eq!(place(&exact, "/srv/a:b", file), Ok(folder.join("mine")));
    }

    /// Канал, сокет и устройство в план не попадают; файл без режима считается
    /// обычным.
    #[test]
    fn only_files_and_folders_are_planned() {
        let mut plan = Plan::default();
        let mut unread = Vec::new();
        let mut add = |perm, name: &str| {
            plan.add(ServerPath::new(name), &stat(perm), name.into(), &mut unread)
        };
        assert_eq!(add(0o100644, "/file"), Ok(()));
        assert_eq!(add(0o040755, "/folder"), Ok(()));
        for special in [0o010644, 0o020644, 0o060644, 0o140755] {
            let error = add(special, "/odd").unwrap_err().to_string();
            assert!(
                error.starts_with("/odd is not a regular file"),
                "{special:o}: {error}"
            );
        }
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.folders, [PathBuf::from("/folder")]);
        assert_eq!(unread.len(), 1);
    }

    /// Недоделанное убирается вместе с созданными каталогами, а чужое в них
    /// остаётся.
    #[test]
    fn what_was_not_published_disappears() {
        let scratch = Scratch::new();
        for whole_folder in [false, true] {
            let staging = Staging::new(&scratch.join("new/deep"), ".part").unwrap();
            if whole_folder {
                create_folder(&staging.path).unwrap();
                fs::write(staging.path.join("a"), "a").unwrap();
            } else {
                fs::write(&staging.path, "a").unwrap();
            }
            drop(staging);
            assert!(!scratch.join("new").exists());
        }

        let staging = Staging::new(&scratch.join("new/deep"), ".part").unwrap();
        scratch.file("new/mine.txt", "mine");
        drop(staging);
        assert!(!scratch.join("new/deep").exists());
        assert!(scratch.join("new/mine.txt").exists());
    }

    /// Опубликованное остаётся вместе с каталогами; занятое за время передачи
    /// место не заменяется, даже если его заняла ссылка в никуда.
    #[test]
    fn a_place_taken_meanwhile_is_not_replaced() {
        let scratch = Scratch::new();
        let folder = scratch.join("new/deep");
        let staged = |content: &str| {
            let staging = Staging::new(&folder, ".part").unwrap();
            fs::write(&staging.path, content).unwrap();
            staging
        };
        let target = folder.join("a.txt");
        staged("first").publish(&target).unwrap();
        let error = staged("second").publish(&target).unwrap_err().to_string();
        assert!(error.contains("already exists"), "{error}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "first");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

        #[cfg(unix)]
        {
            let link = folder.join("link");
            std::os::unix::fs::symlink("nowhere", &link).unwrap();
            assert!(staged("third").publish(&link).is_err());
            assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        }
    }

    /// Файл на месте папки назначения — отказ, и файл цел.
    #[test]
    fn a_file_in_the_way_of_the_folder_is_refused() {
        let scratch = Scratch::new();
        let file = scratch.file("taken", "mine");
        assert!(Staging::new(&file.join("deep"), ".part").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
    }
}
