//! Что за файл выбран закрытым ключом: ключ ли это, понимает ли его приложение и
//! нужна ли фраза. Узнаётся по содержимому, а не по имени. Содержимое не покидает
//! этот модуль: ни в ошибки, ни в интерфейс оно не попадает.

use crate::ssh_agent::blob_of;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Serialize;
use std::fs;
use std::io::{ErrorKind, Read as _};
use std::path::Path;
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

/// Что лежит по этому пути.
pub(crate) fn inspect(path: &Path) -> KeyFileCheck {
    let unreadable = |error: std::io::Error| match error.kind() {
        ErrorKind::PermissionDenied => KeyFileState::Forbidden,
        ErrorKind::NotFound | ErrorKind::NotADirectory => KeyFileState::Missing,
        _ => KeyFileState::NotAKey,
    };
    // Канал или устройство читались бы без конца, поэтому вид проверяется до открытия.
    let content = fs::metadata(path).map_err(unreadable).and_then(|metadata| {
        if !metadata.is_file() || metadata.len() > KEY_LIMIT {
            return Err(KeyFileState::NotAKey);
        }
        let mut content = Zeroizing::new(Vec::with_capacity(metadata.len() as usize));
        fs::File::open(path)
            .and_then(|file| file.take(KEY_LIMIT).read_to_end(&mut content))
            .map_err(unreadable)?;
        Ok(content)
    });
    match content {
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
        Some("OPENSSH PRIVATE KEY") => return openssh(lines),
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

/// Читает заголовок ключа OpenSSH: он не зашифрован и называет шифр и тип.
fn openssh<'a>(lines: impl Iterator<Item = &'a str>) -> KeyFileCheck {
    let mut body = Zeroizing::new(String::with_capacity(KEY_LIMIT as usize));
    lines
        .take_while(|line| !line.starts_with("-----END "))
        .for_each(|line| body.push_str(line));
    let blob = Zeroizing::new(STANDARD.decode(body.as_bytes()).unwrap_or_default());
    let header = || {
        let mut rest = blob.strip_prefix(OPENSSH_MAGIC)?;
        let cipher = string(&mut rest)?;
        // Название и настройки того, как фраза превращается в ключ.
        string(&mut rest)?;
        string(&mut rest)?;
        let (_count, mut rest) = rest.split_at_checked(4)?;
        let algorithm = string(&mut string(&mut rest)?)?;
        Some((
            cipher != b"none",
            std::str::from_utf8(algorithm).ok()?.to_string(),
        ))
    };
    match header() {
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
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    /// Временная папка для ключей; удаляется вместе с ними.
    struct Folder(PathBuf);

    impl Folder {
        /// Создаёт пустую папку.
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("sbx-keys-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        /// Создаёт ключ программой OpenSSH.
        fn keygen(&self, name: &str, arguments: &[&str]) {
            let done = Command::new("ssh-keygen")
                .args(["-q", "-C", "", "-f"])
                .arg(self.0.join(name))
                .args(arguments)
                .status()
                .unwrap();
            assert!(done.success(), "{name}");
        }

        /// Кладёт файл с таким текстом.
        fn write(&self, name: &str, text: &[u8]) {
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
