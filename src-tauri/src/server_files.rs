//! Файлы сервера через SFTP.
//!
//! Обёртка над `ssh2::Sftp`: только здесь путь сервера превращается в `Path`.
//! В Windows библиотека заменяет обратную черту в имени на `/`, а на имени не из
//! UTF-8 паникует; здесь первое отклоняется, а второе становится ошибкой.

use crate::server_path::{is_plain_name, ServerPath};
use serde::Serialize;
use ssh2::{Error, ErrorCode, File, FileStat, OpenFlags, OpenType, RenameFlags, Sftp};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

/// Код ошибки для имени, которое отсюда серверу не передать или от него не
/// принять: `LIBSSH2_ERROR_INVAL`, им же отвечает сама библиотека.
pub(crate) const UNSUPPORTED_NAME: ErrorCode = ErrorCode::Session(-34);
/// Код, которым libssh2 сообщает о конце каталога (`LIBSSH2_ERROR_FILE`).
const END_OF_FOLDER: ErrorCode = ErrorCode::Session(-16);

/// Ответ SFTP «нет такого файла».
const NO_SUCH_FILE: ErrorCode = ErrorCode::SFTP(2);
/// Ответ SFTP «нет такого пути»: его дают серверы новее третьей версии протокола.
const NO_SUCH_PATH: ErrorCode = ErrorCode::SFTP(10);

/// Говорит ли код ответа, что по пути ничего нет. Любой другой отказ не значит,
/// что путь свободен.
pub(crate) fn is_missing(code: ErrorCode) -> bool {
    matches!(code, NO_SUCH_FILE | NO_SUCH_PATH)
}

/// Вид записи по её собственным свойствам: ссылка остаётся ссылкой.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum EntryKind {
    File,
    Directory,
    Symlink,
    /// Сокет, канал, устройство.
    Other,
}

impl EntryKind {
    /// Вид записи по режиму из ответа SFTP. Запись без режима считается файлом:
    /// так её хотя бы можно попробовать открыть.
    pub(crate) fn of(stat: &FileStat) -> Self {
        match stat.perm.map(|perm| perm & 0o170000) {
            Some(0o040000) => Self::Directory,
            Some(0o120000) => Self::Symlink,
            Some(0o100000) | None => Self::File,
            Some(_) => Self::Other,
        }
    }
}

/// Канал SFTP одного соединения.
pub(crate) struct ServerFiles(Sftp);

/// Открытая для чтения папка.
pub(crate) struct Folder(File);

/// Ошибка об имени, которое не пройдёт через библиотеку.
fn unsupported_name() -> Error {
    Error::new(
        UNSUPPORTED_NAME,
        "the name cannot be passed on from this system",
    )
}

/// Путь для библиотеки или отказ.
fn library(path: &ServerPath) -> Result<PathBuf, Error> {
    path.for_library().ok_or_else(unsupported_name)
}

/// Вызывает то, что возвращает имена. В Windows `ssh2` паникует на имени не из
/// UTF-8, а прислать его может любой сервер.
fn guarded<T>(call: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| Err(unsupported_name()))
}

impl ServerFiles {
    /// Оборачивает открытый канал.
    pub(crate) fn new(sftp: Sftp) -> Self {
        Self(sftp)
    }

    /// Свойства самой записи; по ссылке не идёт.
    pub(crate) fn lstat(&self, path: &ServerPath) -> Result<FileStat, Error> {
        self.0.lstat(&library(path)?)
    }

    /// Свойства записи, на которую ведёт путь.
    pub(crate) fn stat(&self, path: &ServerPath) -> Result<FileStat, Error> {
        self.0.stat(&library(path)?)
    }

    /// Меняет свойства записи; незаполненные остаются.
    pub(crate) fn setstat(&self, path: &ServerPath, stat: FileStat) -> Result<(), Error> {
        self.0.setstat(&library(path)?, stat)
    }

    /// Настоящий путь после раскрытия ссылок.
    pub(crate) fn realpath(&self, path: &ServerPath) -> Result<ServerPath, Error> {
        let path = library(path)?;
        guarded(|| self.0.realpath(&path)).map(|real| ServerPath::from_library(&real))
    }

    /// Куда ведёт ссылка, как она записана.
    pub(crate) fn readlink(&self, path: &ServerPath) -> Result<ServerPath, Error> {
        let path = library(path)?;
        guarded(|| self.0.readlink(&path)).map(|target| ServerPath::from_library(&target))
    }

    /// Открывает файл для чтения.
    pub(crate) fn open(&self, path: &ServerPath) -> Result<File, Error> {
        self.0.open(library(path)?)
    }

    /// Создаёт новый файл с этими правами; занятое имя — ошибка.
    pub(crate) fn create(&self, path: &ServerPath, mode: i32) -> Result<File, Error> {
        let flags = OpenFlags::WRITE | OpenFlags::EXCLUSIVE;
        self.0
            .open_mode(library(path)?, flags, mode, OpenType::File)
    }

    /// Открывает папку для чтения по одной записи.
    pub(crate) fn open_folder(&self, path: &ServerPath) -> Result<Folder, Error> {
        self.0.opendir(library(path)?).map(Folder)
    }

    /// Все записи папки вместе с их путями. Имя, которое не принять, — ошибка:
    /// вызывающий обходит папку целиком и не вправе пропустить запись молча.
    pub(crate) fn read_folder(
        &self,
        path: &ServerPath,
    ) -> Result<Vec<(ServerPath, FileStat)>, Error> {
        let mut folder = self.open_folder(path)?;
        let mut entries = Vec::new();
        while let Some(entry) = folder.next() {
            let (name, stat) = entry?;
            entries.push((path.join(name), stat));
        }
        Ok(entries)
    }

    /// Создаёт папку.
    pub(crate) fn mkdir(&self, path: &ServerPath, mode: i32) -> Result<(), Error> {
        self.0.mkdir(&library(path)?, mode)
    }

    /// Удаляет пустую папку.
    pub(crate) fn rmdir(&self, path: &ServerPath) -> Result<(), Error> {
        self.0.rmdir(&library(path)?)
    }

    /// Удаляет файл или саму ссылку.
    pub(crate) fn unlink(&self, path: &ServerPath) -> Result<(), Error> {
        self.0.unlink(&library(path)?)
    }

    /// Переименовывает без разрешения на замену: занятое имя — ошибка.
    pub(crate) fn rename(&self, from: &ServerPath, to: &ServerPath) -> Result<(), Error> {
        self.0
            .rename(&library(from)?, &library(to)?, Some(RenameFlags::empty()))
    }
}

impl Folder {
    /// Следующая запись: имя и свойства. `None` — записи кончились. Ошибка с
    /// кодом `UNSUPPORTED_NAME` относится к одной записи, и чтение можно
    /// продолжить. Записи `.` и `..` пропущены.
    pub(crate) fn next(&mut self) -> Option<Result<(Vec<u8>, FileStat), Error>> {
        loop {
            return match guarded(|| self.0.readdir()) {
                Err(error) if error.code() == END_OF_FOLDER => None,
                Err(error) => Some(Err(error)),
                Ok((name, stat)) => {
                    let name = ServerPath::from_library(&name).into_bytes();
                    match name.as_slice() {
                        b"." | b".." => continue,
                        plain if is_plain_name(plain) => Some(Ok((name, stat))),
                        _ => Some(Err(unsupported_name())),
                    }
                }
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Паника библиотеки — отказ по одному имени, а не конец приложения.
    #[test]
    fn a_panic_of_the_library_is_an_error() {
        let error = guarded(|| -> Result<(), Error> { panic!("not UTF-8") }).unwrap_err();
        assert_eq!(error.code(), UNSUPPORTED_NAME);
        assert_eq!(guarded(|| Ok(1)).unwrap(), 1);
    }
}
