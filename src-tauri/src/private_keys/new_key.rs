//! Создание ключа: Ed25519 двумя файлами в `~/.ssh`. Существующие файлы не
//! меняются никогда, а от неудачи не остаётся половины ключа.

use super::public_path;
use chrono::NaiveDate;
use ssh_key::getrandom::SysRng;
use ssh_key::rand_core::UnwrapErr;
use ssh_key::{Algorithm, LineEnding, PrivateKey};
use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Имя первого ключа; у следующих за ним стоит номер.
const NAME: &str = "servmgrbox_ed25519";
/// Сколько имён пробовать, прежде чем отказаться.
const NAMES: usize = 100;

/// Обе половины ключа так, как их записывают в файлы.
struct Halves {
    private: Zeroizing<String>,
    public: String,
}

/// Создаёт ключ в этой папке, а если нет и её — вместе с ней. Отвечает путём
/// закрытой половины. Без фразы файл открывается каждому, кто его получит.
///
/// `today` попадает в пометку ключа. Пометка уходит на серверы, поэтому ни имени
/// человека, ни имени компьютера в ней нет.
pub(crate) fn create(folder: &Path, phrase: Option<&str>, today: NaiveDate) -> io::Result<PathBuf> {
    let halves = generate(phrase, today).map_err(io::Error::other)?;
    create_folder(folder)?;
    for number in 1..=NAMES {
        let name = match number {
            1 => NAME.to_string(),
            _ => format!("{NAME}_{number}"),
        };
        let path = folder.join(name);
        match write_both(&path, &halves) {
            // Имя занято: рядом чужой ключ или половина от него.
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
            Ok(()) => return Ok(path),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// Придумывает ключ; с фразой закрытая половина сразу зашифрована.
fn generate(phrase: Option<&str>, today: NaiveDate) -> ssh_key::Result<Halves> {
    // Без случайных чисел системы ключ создавать нельзя: лучше паника, которую
    // команда превратит в отказ, чем предсказуемый ключ.
    let mut random = UnwrapErr(SysRng);
    let mut key = PrivateKey::random(&mut random, Algorithm::Ed25519)?;
    key.set_comment(format!("servmgrbox {today}"));
    let mut public = key.public_key().to_openssh()?;
    public.push('\n');
    if let Some(phrase) = phrase {
        key = key.encrypt(&mut random, phrase)?;
    }
    Ok(Halves {
        private: key.to_openssh(LineEnding::LF)?,
        public,
    })
}

/// Создаёт папку, доступную только пользователю. Права существующей не меняет.
fn create_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    match builder.create(folder) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        done => done,
    }
}

/// Записывает обе половины или ничего.
fn write_both(path: &Path, halves: &Halves) -> io::Result<()> {
    write_new(path, halves.private.as_bytes(), 0o600)?;
    let public = public_path(path);
    write_new(&public, halves.public.as_bytes(), 0o644).inspect_err(|_| discard(path))
}

/// Записывает новый файл с этими правами; существующий не трогает. Недописанный
/// убирает за собой.
fn write_new(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    // Права ставятся при создании: иначе ключ хоть миг могли бы прочитать другие.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(path)?;
    // Сервер запомнит ключ навсегда, поэтому на диске он должен быть раньше.
    file.write_all(content)
        .and_then(|()| file.sync_all())
        .inspect_err(|_| discard(path))
}

/// Убирает файл, созданный здесь же. Удалить его не вышло — причина записи важнее.
fn discard(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        eprintln!("Could not remove an unfinished key file: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Folder;
    use super::super::{fits, inspect, public_half, public_key, KeyFileState, PhraseCheck};
    use super::*;
    use crate::ssh_agent::blob_of;
    use std::process::Command;

    /// День, который попадает в пометку.
    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 28).unwrap()
    }

    /// Имена файлов папки по порядку.
    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Ключ с фразой и без неё принимает настоящая программа, а половины сходятся.
    #[test]
    fn openssh_accepts_a_new_key() {
        let folder = Folder::new();
        for (phrase, state) in [
            (None, KeyFileState::Ready),
            (Some("тайная фраза"), KeyFileState::Encrypted),
        ] {
            let path = create(&folder.0, phrase, day()).unwrap();
            assert_eq!(inspect(&path).state, state);
            let line = public_key(&public_path(&path)).unwrap();
            assert!(line.starts_with("ssh-ed25519 "), "{line}");
            assert!(line.ends_with(" servmgrbox 2026-12-28"), "{line}");
            assert_eq!(public_half(&path), blob_of(&line));
            let output = Command::new("ssh-keygen")
                .args(["-y", "-P", phrase.unwrap_or_default(), "-f"])
                .arg(&path)
                .output()
                .unwrap();
            let printed = String::from_utf8(output.stdout).unwrap();
            assert_eq!(blob_of(&printed), blob_of(&line), "{:?}", output.stderr);
            if let Some(phrase) = phrase {
                assert_eq!(fits(&path, phrase), PhraseCheck::Fits);
            }
        }
        assert_eq!(names(&folder.0).len(), 4);
    }

    /// Папка и файлы закрыты от остальных с самого начала, а права существующей
    /// папки не меняются.
    #[cfg(unix)]
    #[test]
    fn the_files_are_closed_to_others() {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let folder = Folder::new();
        let ssh = folder.0.join(".ssh");
        let path = create(&ssh, None, day()).unwrap();
        assert_eq!((mode(&ssh), mode(&path)), (0o700, 0o600));
        // Открытую половину umask может только сузить.
        assert_eq!(mode(&public_path(&path)) & !0o644, 0);
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
        create(&ssh, None, day()).unwrap();
        assert_eq!(mode(&ssh), 0o755);
    }

    /// Занятое имя пропускается, если занята хоть одна из половин, и чужие файлы
    /// остаются прежними.
    #[test]
    fn taken_names_are_left_alone() {
        let folder = Folder::new();
        folder.write(NAME, b"mine");
        folder.write("servmgrbox_ed25519_2.pub", b"mine too");
        let path = create(&folder.0, None, day()).unwrap();
        assert_eq!(path, folder.0.join("servmgrbox_ed25519_3"));
        assert_eq!(fs::read(folder.0.join(NAME)).unwrap(), b"mine");
        assert_eq!(
            names(&folder.0),
            [
                "servmgrbox_ed25519",
                "servmgrbox_ed25519_2.pub",
                "servmgrbox_ed25519_3",
                "servmgrbox_ed25519_3.pub"
            ]
        );
    }

    /// Если вторая половина не записалась, от ключа не остаётся ничего.
    #[test]
    fn half_a_key_is_not_left_behind() {
        let folder = Folder::new();
        let halves = generate(None, day()).unwrap();
        fs::create_dir(folder.0.join("id.pub")).unwrap();
        assert!(write_both(&folder.0.join("id"), &halves).is_err());
        assert_eq!(names(&folder.0), ["id.pub"]);
        // Вместо папки файл: причину называет система.
        folder.write("file", b"");
        assert!(create(&folder.0.join("file"), None, day()).is_err());
    }
}
