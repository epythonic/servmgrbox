//! Ключ, которым подключено само приложение: его открытая половина нужна,
//! чтобы отметить ключ в списке и не дать удалить его по ошибке.
//!
//! Закрытый ключ не расшифровывается: в файле формата OpenSSH открытая половина
//! лежит в незашифрованном заголовке. У старых файлов PEM её там нет, и тогда
//! она берётся из соседнего файла `.pub`. Он идёт вторым, потому что может
//! остаться от другого ключа.

use super::line::{parse_key_line, split_part};
use crate::authorized_keys::OwnKey;
use crate::local_path::expand_home;
use crate::models::{AuthMethod, ServerProfile};
use crate::ssh_agent::blob_of;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::Read;
use std::path::Path;
use zeroize::Zeroizing;

/// Больше этого файл ключа не бывает.
const KEY_FILE_LIMIT: u64 = 64 * 1024;
/// Начало данных закрытого ключа в формате OpenSSH.
const MAGIC: &[u8] = b"openssh-key-v1\0";

/// Что известно о ключе, которым вошло приложение.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ConnectionKey {
    /// Вошло по паролю.
    None,
    /// Вошло по ключу, но открытую половину узнать не удалось.
    Unknown,
    /// Данные открытой половины.
    Known(Vec<u8>),
}

impl ConnectionKey {
    /// Тот ли это ключ.
    pub(super) fn is(&self, blob: &[u8]) -> OwnKey {
        match self {
            Self::None => OwnKey::No,
            Self::Unknown => OwnKey::Unknown,
            Self::Known(own) if own == blob => OwnKey::Yes,
            Self::Known(_) => OwnKey::No,
        }
    }
}

/// Читает небольшой файл этого компьютера; `None`, если его нет или он больше
/// предела.
fn read_small(path: &Path) -> Option<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(Vec::new());
    std::fs::File::open(path)
        .ok()?
        .take(KEY_FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= KEY_FILE_LIMIT).then_some(bytes)
}

/// Открытая половина из заголовка закрытого ключа OpenSSH. Пароль ключа для
/// этого не нужен.
fn public_half(private: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(private).ok()?;
    let body = text
        .split_once("-----BEGIN OPENSSH PRIVATE KEY-----")?
        .1
        .split_once("-----END")?
        .0;
    let body = Zeroizing::new(
        body.bytes()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect::<Vec<_>>(),
    );
    let data = Zeroizing::new(STANDARD.decode(body.as_slice()).ok()?);
    // Шифр, способ получить его ключ из пароля и параметры этого способа.
    let mut rest = data.strip_prefix(MAGIC)?;
    for _ in 0..3 {
        rest = split_part(rest)?.1;
    }
    // Число ключей в файле: OpenSSH пишет ровно один.
    let (public, _) = split_part(rest.strip_prefix(&1u32.to_be_bytes())?)?;
    Some(public.to_vec())
}

/// Открытая половина ключа из этого файла или из соседнего `.pub`.
fn key_from(path: &Path) -> ConnectionKey {
    if let Some(blob) = read_small(path).and_then(|private| public_half(&private)) {
        return ConnectionKey::Known(blob);
    }
    let mut public = path.as_os_str().to_owned();
    public.push(".pub");
    read_small(Path::new(&public))
        .and_then(|public| parse_key_line(public.trim_ascii()))
        .map_or(ConnectionKey::Unknown, |key| ConnectionKey::Known(key.blob))
}

/// Ключ, которым подключается этот профиль. Читает файлы на компьютере
/// пользователя; наружу отдаёт только открытую половину.
pub(super) fn connection_key(profile: &ServerProfile) -> ConnectionKey {
    match (&profile.auth_method, profile.key_path.as_deref()) {
        (AuthMethod::Password, _) => ConnectionKey::None,
        (AuthMethod::PrivateKey, None) => ConnectionKey::Unknown,
        (AuthMethod::PrivateKey, Some(path)) => key_from(&expand_home(path)),
        (AuthMethod::Agent, _) => profile
            .agent_key
            .as_deref()
            .and_then(blob_of)
            .map_or(ConnectionKey::Unknown, ConnectionKey::Known),
    }
}

#[cfg(test)]
mod tests {
    use super::super::line::tests::{ED, NEW};
    use super::*;

    /// Папка одного теста; удаляется вместе со значением.
    struct Folder(std::path::PathBuf);

    impl Folder {
        /// Создаёт пустую папку с неповторимым именем.
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("servmgrbox-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Файл закрытого ключа, в заголовке которого лежит эта открытая половина.
    /// Закрытая часть — выдумка: читать её здесь незачем.
    fn private_file(cipher: &str, public: &[u8]) -> String {
        let mut data = MAGIC.to_vec();
        let mut part = |bytes: &[u8]| {
            data.extend_from_slice(&u32::try_from(bytes.len()).unwrap().to_be_bytes());
            data.extend_from_slice(bytes);
        };
        part(cipher.as_bytes());
        part(b"bcrypt");
        part(&[9; 24]);
        data.extend_from_slice(&1u32.to_be_bytes());
        data.extend_from_slice(&u32::try_from(public.len()).unwrap().to_be_bytes());
        data.extend_from_slice(public);
        data.extend_from_slice(&[5; 64]);
        let text = STANDARD
            .encode(data)
            .as_bytes()
            .chunks(70)
            .map(|line| String::from_utf8_lossy(line).to_string())
            .collect::<Vec<_>>()
            .join("\n");
        format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{text}\n-----END OPENSSH PRIVATE KEY-----\n")
    }

    /// Открытая половина берётся из заголовка, а без него — из `.pub`.
    #[test]
    fn the_public_half_is_found_in_either_place() {
        let blob = |line: &str| parse_key_line(line.as_bytes()).unwrap().blob;
        let folder = Folder::new();
        let path = folder.0.join("id");
        assert_eq!(key_from(&path), ConnectionKey::Unknown);

        // Старый PEM: открытой половины в файле нет.
        std::fs::write(
            &path,
            "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----\n",
        )
        .unwrap();
        assert_eq!(key_from(&path), ConnectionKey::Unknown);
        std::fs::write(folder.0.join("id.pub"), format!("{NEW}\n")).unwrap();
        assert_eq!(key_from(&path), ConnectionKey::Known(blob(NEW)));

        // Заголовок самого ключа важнее чужого `.pub`; пароль ключа не мешает.
        for cipher in ["none", "aes256-ctr"] {
            std::fs::write(&path, private_file(cipher, &blob(ED))).unwrap();
            assert_eq!(key_from(&path), ConnectionKey::Known(blob(ED)), "{cipher}");
        }
        // Испорченный заголовок не выдаётся за ключ.
        std::fs::write(
            &path,
            private_file("none", &blob(ED)).replace("b3Blbn", "AAAAAA"),
        )
        .unwrap();
        std::fs::remove_file(folder.0.join("id.pub")).unwrap();
        assert_eq!(key_from(&path), ConnectionKey::Unknown);
    }

    /// Свой ключ узнаётся по данным, а вход по паролю своего ключа не имеет.
    #[test]
    fn the_own_key_is_told_from_the_others() {
        let own = ConnectionKey::Known(vec![1, 2]);
        assert_eq!(own.is(&[1, 2]), OwnKey::Yes);
        assert_eq!(own.is(&[1, 3]), OwnKey::No);
        assert_eq!(ConnectionKey::Unknown.is(&[1]), OwnKey::Unknown);
        assert_eq!(ConnectionKey::None.is(&[1]), OwnKey::No);
    }

    /// Ключ агента известен из профиля: спрашивать агента для этого не нужно.
    #[test]
    fn the_key_of_an_agent_is_known() {
        let mut profile: ServerProfile = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "a", "host": "a", "port": 22, "username": "root",
            "authMethod": "agent", "agentKey": ED, "tags": [], "notes": "",
            "favorite": false, "createdAt": "", "updatedAt": "",
        }))
        .unwrap();
        let blob = parse_key_line(ED.as_bytes()).unwrap().blob;
        assert_eq!(connection_key(&profile), ConnectionKey::Known(blob));
        profile.agent_key = None;
        assert_eq!(connection_key(&profile), ConnectionKey::Unknown);
    }

    /// Ключи, созданные настоящим `ssh-keygen`: обычный, с паролем и старый PEM.
    #[test]
    #[ignore = "needs ssh-keygen on this computer"]
    fn live_keys_made_by_ssh_keygen_are_recognised() {
        let folder = Folder::new();
        for (name, arguments, readable) in [
            ("plain", &["-t", "ed25519", "-N", ""][..], true),
            ("locked", &["-t", "ecdsa", "-N", "secret words"], true),
            ("old", &["-t", "rsa", "-m", "PEM", "-N", ""], false),
        ] {
            let path = folder.0.join(name);
            let made = std::process::Command::new("ssh-keygen")
                .arg("-q")
                .args(arguments)
                .arg("-f")
                .arg(&path)
                .status()
                .unwrap();
            assert!(made.success(), "{name}");
            let public = folder.0.join(format!("{name}.pub"));
            let line = std::fs::read(&public).unwrap();
            let blob = parse_key_line(&line).unwrap().blob;
            assert_eq!(
                key_from(&path),
                ConnectionKey::Known(blob.clone()),
                "{name}"
            );
            std::fs::remove_file(&public).unwrap();
            let wanted = if readable {
                ConnectionKey::Known(blob)
            } else {
                ConnectionKey::Unknown
            };
            assert_eq!(key_from(&path), wanted, "{name} without .pub");
        }
    }
}
