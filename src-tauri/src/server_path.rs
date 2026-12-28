//! Путь на сервере.
//!
//! Это не путь этого компьютера: разделитель всегда `/`, обратная черта —
//! обычный знак имени, а само имя — байты, не обязательно UTF-8. Тип
//! `std::path::Path` верен для него, только пока приложение работает в Unix: в
//! Windows он не считает `/etc` абсолютным путём и ставит при склейке `\`.
//!
//! В `Path` путь превращается только перед самым вызовом `ssh2`
//! (`server_files.rs`).

use crate::file_failure::{FileFailure, FileReason};
use crate::AppError;
use std::borrow::Cow;
use std::ffi::OsString;
use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Имена устройств Windows: файла с таким именем в ней не создать, какое бы
/// расширение ни стояло после.
const WINDOWS_DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Путь файла или папки на сервере.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct ServerPath(Vec<u8>);

impl ServerPath {
    /// Путь, записанный в коде или уже проверенный.
    pub(crate) fn new(text: &str) -> Self {
        Self(text.as_bytes().to_vec())
    }

    /// Проверяет путь, пришедший из интерфейса. Вызывается до открытия
    /// соединения: отказ не стоит обращения к серверу.
    ///
    /// Строка используется байт в байт. Пробел на краю имени — часть имени: после
    /// обрезки удаление каталога `data␠` попало бы в соседний `data` (пункт 1.7
    /// аудита). Пустой и относительный путь отклоняются: SFTP считал бы их от
    /// домашнего каталога, и удаление пустого пути стёрло бы его содержимое.
    /// Компоненты `.` и `..` отклоняются, чтобы путь называл ровно то, что видел
    /// пользователь; интерфейс переход вверх считает сам.
    pub(crate) fn parse(value: &str) -> Result<Self, AppError> {
        if value.is_empty() {
            return Err("The remote path is empty".into());
        }
        if value.contains('\0') {
            return Err("The remote path contains a NUL byte".into());
        }
        let path = Self::new(value);
        if !path.is_absolute() {
            return Err(format!(
                "The remote path must be absolute, starting with a slash: {value}"
            )
            .into());
        }
        if value
            .split('/')
            .any(|component| component == "." || component == "..")
        {
            return Err(format!(
                "The remote path must be written out in full, without . or .. parts: {value}"
            )
            .into());
        }
        if !path.reaches_the_server(cfg!(windows)) {
            return Err(FileFailure::new(FileReason::UnsupportedName, &path).into());
        }
        Ok(path)
    }

    /// Начинается ли путь от корня сервера.
    pub(crate) fn is_absolute(&self) -> bool {
        self.0.starts_with(b"/")
    }

    /// Путь без косых черт в конце; у корня он пуст.
    fn trimmed(&self) -> &[u8] {
        let end = self.0.iter().rposition(|byte| *byte != b'/');
        &self.0[..end.map_or(0, |last| last + 1)]
    }

    /// Имя последней части; `None` у корня.
    pub(crate) fn file_name(&self) -> Option<&[u8]> {
        self.trimmed()
            .rsplit(|byte| *byte == b'/')
            .next()
            .filter(|name| !name.is_empty())
    }

    /// Папка, в которой лежит путь; `None` у корня.
    pub(crate) fn parent(&self) -> Option<Self> {
        let path = self.trimmed();
        let cut = path.iter().rposition(|byte| *byte == b'/')?;
        let folder = Self(path[..cut].to_vec());
        Some(match folder.trimmed() {
            [] => Self::new("/"),
            folder => Self(folder.to_vec()),
        })
    }

    /// Запись с этим именем внутри папки.
    pub(crate) fn join(&self, name: impl AsRef<[u8]>) -> Self {
        Self([self.trimmed(), b"/", name.as_ref()].concat())
    }

    /// Соседняя запись с другим именем.
    pub(crate) fn with_file_name(&self, name: impl AsRef<[u8]>) -> Self {
        self.parent().unwrap_or_else(|| Self::new("/")).join(name)
    }

    /// Дописывает относительный путь этого компьютера по частям: его разделитель
    /// в Windows другой. Пустой путь ничего не меняет. Ошибка — имя, которое
    /// серверу не передать.
    pub(crate) fn join_local(&self, relative: &Path) -> Result<Self, AppError> {
        relative
            .components()
            .filter(|component| *component != Component::CurDir)
            .try_fold(self.clone(), |path, component| match component {
                Component::Normal(name) => Ok(path.join(local_bytes(Path::new(name))?)),
                _ => Err(format!("{} is not a plain path", relative.display()).into()),
            })
    }

    /// Байты пути.
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// Текст пути для показа и для аргумента команды. Байты не из UTF-8 заменены.
    pub(crate) fn text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }

    /// Дойдёт ли путь до сервера без изменений. В Windows `ssh2` заменяет
    /// обратную черту на `/`, и действие пришлось бы на другой файл, а имя не
    /// из UTF-8 не принимает.
    pub(crate) fn reaches_the_server(&self, windows: bool) -> bool {
        !windows || (!self.0.contains(&b'\\') && std::str::from_utf8(&self.0).is_ok())
    }

    /// Путь в виде, который понимает `ssh2`; `None`, если он дошёл бы другим.
    pub(crate) fn for_library(&self) -> Option<PathBuf> {
        self.reaches_the_server(cfg!(windows))
            .then(|| os_string(&self.0))
            .flatten()
            .map(PathBuf::from)
    }

    /// Путь из ответа `ssh2`.
    pub(crate) fn from_library(path: &Path) -> Self {
        // В Windows ответ всегда из UTF-8: другой `ssh2` не отдаёт.
        Self(local_bytes(path).unwrap_or_else(|_| path.to_string_lossy().into_owned().into_bytes()))
    }
}

impl fmt::Display for ServerPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text())
    }
}

/// Имя этого компьютера байтами; ошибка, если в нём есть то, что в байты
/// UTF-8 не превратить (одинокая половина пары в Windows).
fn local_bytes(name: &Path) -> Result<Vec<u8>, AppError> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Ok(name.as_os_str().as_bytes().to_vec())
    }
    #[cfg(not(unix))]
    {
        name.to_str()
            .map(|name| name.as_bytes().to_vec())
            .ok_or_else(|| format!("{} is not a valid Unicode name", name.display()).into())
    }
}

/// Байты строкой этого компьютера; `None`, если она таких не хранит.
fn os_string(bytes: &[u8]) -> Option<OsString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Some(std::ffi::OsStr::from_bytes(bytes).to_os_string())
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(bytes).ok().map(OsString::from)
    }
}

/// Называет ли имя из ответа сервера одну запись его папки. Честный сервер
/// других не присылает, а враждебный так вывел бы путь за её пределы.
pub(crate) fn is_plain_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name != b"."
        && name != b".."
        && !name.iter().any(|byte| matches!(byte, b'/' | 0))
}

/// Имя записи сервера для файла на этом компьютере; `None`, если система
/// такого не создаст или поймёт иначе.
pub(crate) fn local_name(name: &[u8]) -> Option<OsString> {
    (is_plain_name(name) && (!cfg!(windows) || windows_accepts(name)))
        .then(|| os_string(name))
        .flatten()
}

/// Создаст ли Windows файл с ровно таким именем. `a:b` стало бы потоком внутри
/// файла `a`, точка и пробел в конце пропали бы, а `nul` — устройство.
fn windows_accepts(name: &[u8]) -> bool {
    let Ok(name) = std::str::from_utf8(name) else {
        return false;
    };
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_lowercase();
    let numbered = |device: &str| {
        stem.strip_prefix(device).is_some_and(|rest| {
            matches!(
                rest,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    };
    !name.contains(|sign: char| {
        sign.is_control() || matches!(sign, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) && !name.ends_with(['.', ' '])
        && !WINDOWS_DEVICES.contains(&stem.as_str())
        && !numbered("com")
        && !numbered("lpt")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Путь из текста.
    fn path(text: &str) -> ServerPath {
        ServerPath::new(text)
    }

    /// Абсолютный путь без подъёма вверх принимается как есть.
    #[test]
    fn a_path_from_the_interface_is_used_byte_for_byte() {
        for text in [
            "/etc/hosts",
            "/",
            "/srv/data ",
            "/srv/ data",
            "/srv/..data",
            "/srv/.env",
        ] {
            assert_eq!(ServerPath::parse(text), Ok(path(text)));
        }
        for text in [
            "",
            " /srv/data",
            "etc/hosts",
            "~/notes",
            ".",
            "/var/www/..",
            "/var/../etc",
            "/var/./www",
            "/var/www/.",
            "/srv/a\0b",
        ] {
            assert!(ServerPath::parse(text).is_err(), "{text:?}");
        }
    }

    /// Части пути делит только `/`: обратная черта остаётся в имени.
    #[test]
    fn only_a_slash_divides_a_path() {
        for (text, folder, name) in [
            ("/srv/a", Some("/srv"), Some("a")),
            ("/a", Some("/"), Some("a")),
            ("/srv/a\\b", Some("/srv"), Some("a\\b")),
            ("/srv//a//", Some("/srv"), Some("a")),
            ("/", None, None),
            ("//", None, None),
        ] {
            assert_eq!(path(text).parent(), folder.map(path), "{text}");
            assert_eq!(path(text).file_name(), name.map(str::as_bytes), "{text}");
        }
        assert_eq!(path("/").join("a"), path("/a"));
        assert_eq!(path("/srv/").join("a b"), path("/srv/a b"));
        assert_eq!(path("/srv/a").with_file_name("b"), path("/srv/b"));
    }

    /// Относительный путь компьютера переносится по частям.
    #[test]
    fn a_local_path_is_carried_over_by_parts() {
        let relative: PathBuf = ["css", "deep", "a b.css"].iter().collect();
        assert_eq!(
            path("/srv").join_local(&relative),
            Ok(path("/srv/css/deep/a b.css"))
        );
        assert_eq!(path("/srv").join_local(Path::new("")), Ok(path("/srv")));
        assert!(path("/srv").join_local(Path::new("../etc")).is_err());
    }

    /// Имя, которое библиотека изменила бы, в Windows до неё не доходит.
    #[test]
    fn windows_sends_only_names_that_arrive_unchanged() {
        let broken = path("/srv").join(b"caf\xe9");
        for (path, windows) in [
            (path("/srv/a b"), true),
            (path("/srv/a\\b"), false),
            (broken, false),
        ] {
            assert!(path.reaches_the_server(false), "{path}");
            assert_eq!(path.reaches_the_server(true), windows, "{path}");
        }
    }

    /// Байты имени не теряются на пути к библиотеке и обратно.
    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_text_survives() {
        let broken = path("/srv").join(b"caf\xe9");
        assert_eq!(
            ServerPath::from_library(&broken.for_library().unwrap()),
            broken
        );
        assert_eq!(broken.text(), "/srv/caf\u{fffd}");
    }

    /// Имя из ответа сервера не выводит за пределы папки, а имя, которое
    /// Windows поймёт иначе, не принимается.
    #[test]
    fn names_from_the_server_stay_inside_the_folder() {
        for name in ["", ".", "..", "a/b", "/etc", "a\0"] {
            assert!(!is_plain_name(name.as_bytes()), "{name:?}");
        }
        for name in [
            "a.txt",
            "con-fig",
            "common.log",
            "com",
            "com10",
            "привет",
            ".env",
        ] {
            assert!(windows_accepts(name.as_bytes()), "{name}");
        }
        for name in [
            "a:b", "a\\b", "a?", "end.", "end ", "nul", "CON.txt", "com1.log", "a\nb",
        ] {
            assert!(!windows_accepts(name.as_bytes()), "{name:?}");
        }
    }
}
