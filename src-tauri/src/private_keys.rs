//! Что за файл выбран закрытым ключом: ключ ли это, понимает ли его приложение и
//! нужна ли фраза. Узнаётся по содержимому, а не по имени. Содержимое не покидает
//! этот модуль: ни в ошибки, ни в интерфейс оно не попадает.
//!
//! Здесь же ключ создают (`new_key.rs`) и сверяют с ним фразу (`phrase.rs`).

mod new_key;
mod phrase;

pub(crate) use new_key::create;
pub(crate) use phrase::{can_check_phrase, fits, PhraseCheck};

use crate::ssh_agent::{self, blob_of, AgentKey};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Serialize;
use std::fs;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Закрытый ключ из `~/.ssh`, с которым можно подключиться.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshKey {
    pub path: String,
    pub name: String,
    /// Тип ключа так, как его называет OpenSSH; `None`, если файл его не говорит.
    pub algorithm: Option<String>,
    /// Ключ открывается фразой.
    pub encrypted: bool,
}

/// Что за файл указан закрытым ключом.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyFileState {
    Ready,
    /// Закрытый ключ с фразой.
    Encrypted,
    /// Открытая половина ключа: войти с ней нельзя.
    PublicKey,
    /// Формат PuTTY, приложение его не читает.
    Putty,
    /// Ключ в аппаратном брелоке: войти с ним можно только через агент.
    Hardware,
    NotAKey,
    Missing,
    /// Файл есть, но прочитать его не дают.
    Forbidden,
}

/// Ответ о файле ключа. Содержимого в нём нет.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyFileCheck {
    pub state: KeyFileState,
    /// Тип ключа так, как его называет OpenSSH.
    pub algorithm: Option<String>,
}

/// Закрытые ключи меньше; файл больше предела ключом не считается.
const KEY_LIMIT: u64 = 64 * 1024;
/// Начало двоичной части ключа OpenSSH.
const OPENSSH_MAGIC: &[u8] = b"openssh-key-v1\0";

/// Ключи из папки `~/.ssh` по имени: только те, с которыми можно подключиться.
pub(crate) fn list(ssh_dir: &Path) -> Vec<SshKey> {
    let mut keys: Vec<SshKey> = fs::read_dir(ssh_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let check = inspect(&path);
            let encrypted = match check.state {
                KeyFileState::Ready => false,
                KeyFileState::Encrypted => true,
                _ => return None,
            };
            Some(SshKey {
                path: path.to_string_lossy().into_owned(),
                name: entry.file_name().to_string_lossy().into_owned(),
                algorithm: check.algorithm,
                encrypted,
            })
        })
        .collect();
    keys.sort_by(|left, right| left.name.cmp(&right.name));
    keys
}

/// Содержимое файла, который может быть ключом, или то, чем он оказался.
fn read(path: &Path) -> Result<Zeroizing<Vec<u8>>, KeyFileState> {
    let unreadable = |error: std::io::Error| match error.kind() {
        ErrorKind::PermissionDenied => KeyFileState::Forbidden,
        ErrorKind::NotFound | ErrorKind::NotADirectory => KeyFileState::Missing,
        _ => KeyFileState::NotAKey,
    };
    // Канал или устройство читались бы без конца, поэтому вид проверяется до открытия.
    let metadata = fs::metadata(path).map_err(unreadable)?;
    if !metadata.is_file() || metadata.len() > KEY_LIMIT {
        return Err(KeyFileState::NotAKey);
    }
    let mut content = Zeroizing::new(Vec::with_capacity(metadata.len() as usize));
    fs::File::open(path)
        .and_then(|file| file.take(KEY_LIMIT).read_to_end(&mut content))
        .map_err(unreadable)?;
    Ok(content)
}

/// Что лежит по этому пути.
pub(crate) fn inspect(path: &Path) -> KeyFileCheck {
    match read(path) {
        Ok(content) => recognise(&content),
        Err(state) => state.into(),
    }
}

/// Строка открытого ключа из этого файла; `None`, если там не открытый ключ,
/// которым можно войти.
pub(crate) fn public_key(path: &Path) -> Option<String> {
    if inspect(path).state != KeyFileState::PublicKey {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let line = text.trim_start().lines().next()?.trim_end();
    blob_of(line).map(|_| line.to_string())
}

/// Путь к открытой половине рядом с закрытой: то же имя с `.pub`.
fn public_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".pub");
    name.into()
}

/// Данные открытой половины закрытого ключа. Фраза для этого не нужна: в файле
/// OpenSSH половина лежит в незашифрованном заголовке. У старых файлов PEM её там
/// нет, и тогда она берётся из соседнего `.pub`; он идёт вторым, потому что может
/// остаться от другого ключа.
pub(crate) fn public_half(path: &Path) -> Option<Vec<u8>> {
    let from_header = read(path).ok().and_then(|content| {
        let text = std::str::from_utf8(&content).ok()?;
        Some(Header::of(&openssh_blob(text)?)?.public.to_vec())
    });
    from_header.or_else(|| blob_of(&public_key(&public_path(path))?))
}

/// Строка открытой половины закрытого ключа для файла ключей на сервере. Пометка
/// берётся из соседнего `.pub`, если он от этого же ключа.
pub(crate) fn public_line(path: &Path) -> Option<String> {
    let blob = public_half(path)?;
    let line = public_key(&public_path(path)).filter(|line| blob_of(line).as_ref() == Some(&blob));
    line.or_else(|| {
        let name = "servmgrbox".to_string();
        Some(ssh_agent::public_line(&AgentKey { blob, name }))
    })
}

/// Узнаёт вид ключа по содержимому файла.
fn recognise(content: &[u8]) -> KeyFileCheck {
    let Ok(text) = std::str::from_utf8(content) else {
        return KeyFileState::NotAKey.into();
    };
    let text = text.trim_start();
    if text.starts_with("PuTTY-User-Key-File-") {
        return KeyFileState::Putty.into();
    }
    if text.starts_with("---- BEGIN SSH2 PUBLIC KEY")
        || text.starts_with("-----BEGIN PUBLIC KEY")
        || is_public_line(text)
    {
        return KeyFileState::PublicKey.into();
    }
    // Перед ключом PEM бывают пояснения, поэтому заголовок ищется по всему файлу.
    let mut lines = text
        .lines()
        .map(str::trim)
        .skip_while(|line| !line.starts_with("-----BEGIN "));
    let label = lines
        .next()
        .and_then(|line| line.strip_prefix("-----BEGIN ")?.strip_suffix("-----"));
    let (encrypted, algorithm) = match label {
        Some("OPENSSH PRIVATE KEY") => return openssh(text),
        Some("ENCRYPTED PRIVATE KEY") => (true, None),
        Some("PRIVATE KEY") => (false, None),
        Some("RSA PRIVATE KEY") => (is_encrypted_pem(lines), Some("ssh-rsa")),
        Some("EC PRIVATE KEY") => (is_encrypted_pem(lines), Some("ecdsa")),
        Some("DSA PRIVATE KEY") => (is_encrypted_pem(lines), Some("ssh-dss")),
        _ => return KeyFileState::NotAKey.into(),
    };
    KeyFileCheck {
        state: state(encrypted),
        algorithm: algorithm.map(str::to_string),
    }
}

/// Ответ о ключе, который приложение понимает.
fn state(encrypted: bool) -> KeyFileState {
    if encrypted {
        KeyFileState::Encrypted
    } else {
        KeyFileState::Ready
    }
}

/// Похожа ли строка на открытый ключ: тип, а за ним тот же тип внутри base64.
fn is_public_line(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let (Some(name), Some(body)) = (words.next(), words.next()) else {
        return false;
    };
    STANDARD
        .decode(body)
        .is_ok_and(|blob| string(&mut blob.as_slice()) == Some(name.as_bytes()))
}

/// Зашифрован ли ключ старого вида: об этом говорит строка под заголовком.
fn is_encrypted_pem<'a>(mut lines: impl Iterator<Item = &'a str>) -> bool {
    lines
        .next()
        .is_some_and(|line| line.starts_with("Proc-Type:") && line.ends_with("ENCRYPTED"))
}

/// Незашифрованное начало ключа OpenSSH.
struct Header<'a> {
    encrypted: bool,
    /// Данные открытой половины.
    public: &'a [u8],
}

impl<'a> Header<'a> {
    /// Читает начало двоичной части; `None`, если это не ключ OpenSSH.
    fn of(blob: &'a [u8]) -> Option<Self> {
        let mut rest = blob.strip_prefix(OPENSSH_MAGIC)?;
        let cipher = string(&mut rest)?;
        // Название и настройки того, как фраза превращается в ключ.
        string(&mut rest)?;
        string(&mut rest)?;
        // Число ключей в файле: OpenSSH пишет ровно один.
        let mut rest = rest.strip_prefix(&1u32.to_be_bytes())?;
        Some(Self {
            encrypted: cipher != b"none",
            public: string(&mut rest)?,
        })
    }

    /// Тип ключа так, как его называет OpenSSH.
    fn algorithm(&self) -> Option<String> {
        let mut public = self.public;
        String::from_utf8(string(&mut public)?.to_vec()).ok()
    }
}

/// Двоичная часть ключа OpenSSH из текста файла.
fn openssh_blob(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let mut body = Zeroizing::new(String::with_capacity(KEY_LIMIT as usize));
    text.lines()
        .map(str::trim)
        .skip_while(|line| *line != "-----BEGIN OPENSSH PRIVATE KEY-----")
        .skip(1)
        .take_while(|line| !line.starts_with("-----END "))
        .for_each(|line| body.push_str(line));
    STANDARD.decode(body.as_bytes()).ok().map(Zeroizing::new)
}

/// Что за ключ OpenSSH в этом тексте.
fn openssh(text: &str) -> KeyFileCheck {
    let blob = openssh_blob(text).unwrap_or_default();
    let known = Header::of(&blob).and_then(|header| Some((header.encrypted, header.algorithm()?)));
    match known {
        // Сам ключ остаётся в брелоке, а в файле только ссылка на него.
        Some((_, algorithm)) if algorithm.starts_with("sk-") => KeyFileCheck {
            state: KeyFileState::Hardware,
            algorithm: Some(algorithm),
        },
        Some((encrypted, algorithm)) => KeyFileCheck {
            state: state(encrypted),
            algorithm: Some(algorithm),
        },
        None => KeyFileState::NotAKey.into(),
    }
}

/// Берёт из начала `bytes` строку с длиной впереди, как их пишет SSH.
fn string<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (length, rest) = bytes.split_first_chunk::<4>()?;
    let (value, rest) = rest.split_at_checked(u32::from_be_bytes(*length) as usize)?;
    *bytes = rest;
    Some(value)
}

impl From<KeyFileState> for KeyFileCheck {
    /// Ответ, в котором о типе ключа сказать нечего.
    fn from(state: KeyFileState) -> Self {
        Self {
            state,
            algorithm: None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::process::Command;

    /// Временная папка для ключей; удаляется вместе с ними.
    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        /// Создаёт пустую папку.
        pub(crate) fn new() -> Self {
            let path = std::env::temp_dir().join(format!("sbx-keys-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        /// Создаёт ключ программой OpenSSH.
        pub(crate) fn keygen(&self, name: &str, arguments: &[&str]) {
            let done = Command::new("ssh-keygen")
                .args(["-q", "-C", "", "-f"])
                .arg(self.0.join(name))
                .args(arguments)
                .status()
                .unwrap();
            assert!(done.success(), "{name}");
        }

        /// Кладёт файл с таким текстом.
        pub(crate) fn write(&self, name: &str, text: &[u8]) {
            fs::write(self.0.join(name), text).unwrap();
        }

        /// Что приложение говорит о файле.
        fn check(&self, name: &str) -> (KeyFileState, Option<String>) {
            let check = inspect(&self.0.join(name));
            (check.state, check.algorithm)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Ключи настоящей программы узнаются, а в список попадают независимо от имени.
    #[test]
    fn keys_of_openssh_are_recognised() {
        let folder = Folder::new();
        folder.keygen("plain", &["-t", "ed25519", "-N", ""]);
        folder.keygen("phrase", &["-t", "ecdsa", "-N", "secret phrase"]);
        folder.keygen("old", &["-t", "rsa", "-b", "2048", "-m", "PEM", "-N", ""]);
        folder.keygen(
            "old-phrase",
            &[
                "-t",
                "rsa",
                "-b",
                "2048",
                "-m",
                "PEM",
                "-N",
                "secret phrase",
            ],
        );
        folder.keygen(
            "pkcs8",
            &[
                "-t",
                "rsa",
                "-b",
                "2048",
                "-m",
                "PKCS8",
                "-N",
                "secret phrase",
            ],
        );
        let ed25519 = Some("ssh-ed25519".to_string());
        let rsa = Some("ssh-rsa".to_string());
        assert_eq!(folder.check("plain"), (KeyFileState::Ready, ed25519));
        assert_eq!(
            folder.check("phrase"),
            (
                KeyFileState::Encrypted,
                Some("ecdsa-sha2-nistp256".to_string())
            )
        );
        assert_eq!(folder.check("old"), (KeyFileState::Ready, rsa.clone()));
        assert_eq!(folder.check("old-phrase"), (KeyFileState::Encrypted, rsa));
        assert_eq!(folder.check("pkcs8"), (KeyFileState::Encrypted, None));
        assert_eq!(folder.check("plain.pub"), (KeyFileState::PublicKey, None));
        folder.write("config", b"Host web\n");
        let names: Vec<(String, bool)> = list(&folder.0)
            .into_iter()
            .map(|key| (key.name, key.encrypted))
            .collect();
        assert_eq!(
            names,
            [
                ("old", false),
                ("old-phrase", true),
                ("phrase", true),
                ("pkcs8", true),
                ("plain", false)
            ]
            .map(|(name, encrypted)| (name.to_string(), encrypted))
        );
    }

    /// Открытая половина берётся из самого ключа, с фразой и без неё, а у старого
    /// вида — из `.pub`.
    #[test]
    fn the_public_half_is_found_in_either_place() {
        let folder = Folder::new();
        assert_eq!(public_half(&folder.0.join("absent")), None);
        for (name, arguments, readable) in [
            ("plain", &["-t", "ed25519", "-N", ""][..], true),
            ("locked", &["-t", "ecdsa", "-N", "secret words"], true),
            (
                "old",
                &["-t", "rsa", "-b", "2048", "-m", "PEM", "-N", ""],
                false,
            ),
        ] {
            folder.keygen(name, arguments);
            let path = folder.0.join(name);
            let public = public_path(&path);
            let half = blob_of(&fs::read_to_string(&public).unwrap()).unwrap();
            assert_eq!(public_half(&path).as_ref(), Some(&half), "{name}");
            // Половина из самого ключа важнее чужого `.pub`.
            fs::remove_file(&public).unwrap();
            assert_eq!(public_half(&path), readable.then_some(half), "{name}");
        }
        fs::copy(folder.0.join("plain"), folder.0.join("other.pub")).unwrap();
        fs::copy(folder.0.join("old"), folder.0.join("other")).unwrap();
        assert_eq!(public_half(&folder.0.join("other")), None);
        // Испорченный заголовок не выдаётся за ключ.
        let text = fs::read_to_string(folder.0.join("plain")).unwrap();
        folder.write("broken", text.replace("b3Blbn", "AAAAAA").as_bytes());
        assert_eq!(public_half(&folder.0.join("broken")), None);
    }

    /// Строка для сервера сохраняет пометку своего `.pub`, а от чужого не берёт
    /// ничего.
    #[test]
    fn the_public_line_belongs_to_the_key() {
        let folder = Folder::new();
        folder.keygen("key", &["-t", "ed25519", "-N", ""]);
        folder.keygen("other", &["-t", "ed25519", "-N", ""]);
        let path = folder.0.join("key");
        let data = STANDARD.encode(public_half(&path).unwrap());
        folder.write("key.pub", format!("ssh-ed25519 {data} mine\n").as_bytes());
        let line = |name: &str| public_line(&folder.0.join(name)).unwrap();
        assert_eq!(line("key"), format!("ssh-ed25519 {data} mine"));
        fs::copy(folder.0.join("other.pub"), folder.0.join("key.pub")).unwrap();
        assert_eq!(line("key"), format!("ssh-ed25519 {data} servmgrbox"));
        fs::remove_file(folder.0.join("key.pub")).unwrap();
        assert_eq!(line("key"), format!("ssh-ed25519 {data} servmgrbox"));
    }

    /// Всё остальное названо тем, что оно есть, а обрезанный ключ — не ключ.
    #[test]
    fn other_files_are_named() {
        let folder = Folder::new();
        folder.write("putty", b"PuTTY-User-Key-File-3: ssh-ed25519\n");
        folder.write("empty", b"");
        folder.write("binary", &[0xff, 0xfe, 0]);
        folder.write("text", b"ssh-ed25519 is a kind of a key\n");
        folder.write(
            "cut",
            b"-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEA\n",
        );
        folder.write("certificate", b"-----BEGIN CERTIFICATE-----\n");
        assert_eq!(folder.check("putty").0, KeyFileState::Putty);
        for name in ["empty", "binary", "text", "cut", "certificate", "."] {
            assert_eq!(folder.check(name).0, KeyFileState::NotAKey, "{name}");
        }
        assert_eq!(folder.check("absent").0, KeyFileState::Missing);
        assert!(list(&folder.0).is_empty());
    }

    /// Ключ в аппаратном брелоке узнаётся по типу в заголовке.
    #[test]
    fn a_hardware_key_is_named() {
        let field = |value: &[u8]| {
            let mut bytes = (value.len() as u32).to_be_bytes().to_vec();
            bytes.extend_from_slice(value);
            bytes
        };
        let mut blob = OPENSSH_MAGIC.to_vec();
        for value in [&b"none"[..], b"none", b""] {
            blob.extend(field(value));
        }
        blob.extend(1u32.to_be_bytes());
        blob.extend(field(&field(b"sk-ssh-ed25519@openssh.com")));
        let text = format!(
            "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----\n",
            STANDARD.encode(blob)
        );
        assert_eq!(recognise(text.as_bytes()).state, KeyFileState::Hardware);
    }

    /// Файл без права на чтение отличён от отсутствующего.
    #[cfg(unix)]
    #[test]
    fn a_closed_file_is_named() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = Folder::new();
        folder.write("closed", b"text");
        let path = folder.0.join("closed");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        // Пользователю root права не мешают.
        if fs::read(&path).is_err() {
            assert_eq!(folder.check("closed").0, KeyFileState::Forbidden);
        }
    }
}
