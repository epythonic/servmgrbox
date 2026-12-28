//! Файл, зашифрованный ключом из пароля: хранилище секретов и список серверов.
//!
//! Устройство одно: отметка вида файла, версия, соль, одноразовое число и
//! зашифрованное содержимое. Файл всегда появляется на своём месте целиком.

use crate::AppError;
use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::{rngs::OsRng, RngCore};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use uuid::Uuid;
use zeroize::Zeroizing;

const SALT_LENGTH: usize = 16;
const NONCE_LENGTH: usize = 12;
const KEY_LENGTH: usize = 32;

/// Соль, из которой вместе с паролем получается ключ.
pub(crate) type Salt = [u8; SALT_LENGTH];
/// Ключ шифрования; стирается из памяти вместе с последним владельцем.
pub(crate) type Key = Zeroizing<[u8; KEY_LENGTH]>;

/// Вид файла: чем он начинается и что из этого защищено шифром.
pub(crate) struct Format {
    /// Отметка вида файла.
    pub magic: &'static [u8],
    pub version: u8,
    /// Проверяет ли шифр отметку и версию вместе с содержимым. В хранилище
    /// паролей этого нет с первой версии, и менять его формат нельзя.
    pub bound: bool,
}

/// Почему файл не разобран на части. Пароля для этого не нужно.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unreadable {
    /// Начинается не с отметки этого вида.
    Foreign,
    /// Записан другой версией; её номер.
    OtherVersion(u8),
    /// Обрывается раньше содержимого.
    CutOff,
}

/// Файл, разобранный на части, но не расшифрованный.
#[derive(Debug)]
pub(crate) struct Sealed<'a> {
    pub salt: Salt,
    nonce: [u8; NONCE_LENGTH],
    ciphertext: &'a [u8],
}

impl Format {
    /// Начало файла: отметка и версия.
    fn header(&self) -> Vec<u8> {
        [self.magic, &[self.version]].concat()
    }

    /// То из начала файла, что шифр проверяет вместе с содержимым.
    fn bound_header(&self) -> Vec<u8> {
        if self.bound {
            self.header()
        } else {
            Vec::new()
        }
    }

    /// Проверяет отметку и версию; отвечает тем, что идёт после них.
    pub(crate) fn strip<'a>(&self, bytes: &'a [u8]) -> Result<&'a [u8], Unreadable> {
        match bytes.strip_prefix(self.magic) {
            None => Err(Unreadable::Foreign),
            Some([]) => Err(Unreadable::CutOff),
            Some([version, rest @ ..]) if *version == self.version => Ok(rest),
            Some([version, ..]) => Err(Unreadable::OtherVersion(*version)),
        }
    }

    /// Разбирает файл на части, не расшифровывая его.
    pub(crate) fn parse<'a>(&self, bytes: &'a [u8]) -> Result<Sealed<'a>, Unreadable> {
        let rest = self.strip(bytes)?;
        let (salt, rest) = rest.split_first_chunk().ok_or(Unreadable::CutOff)?;
        let (nonce, ciphertext) = rest.split_first_chunk().ok_or(Unreadable::CutOff)?;
        if ciphertext.is_empty() {
            return Err(Unreadable::CutOff);
        }
        Ok(Sealed {
            salt: *salt,
            nonce: *nonce,
            ciphertext,
        })
    }

    /// Расшифровывает содержимое. `None`, если пароль не тот или файл изменён:
    /// шифр этого не различает.
    pub(crate) fn open(&self, sealed: &Sealed<'_>, key: &Key) -> Option<Zeroizing<Vec<u8>>> {
        let payload = Payload {
            msg: sealed.ciphertext,
            aad: &self.bound_header(),
        };
        cipher(key)
            .decrypt(Nonce::from_slice(&sealed.nonce), payload)
            .ok()
            .map(Zeroizing::new)
    }

    /// Шифрует содержимое и отвечает целым файлом.
    pub(crate) fn seal(
        &self,
        key: &Key,
        salt: &Salt,
        plaintext: &[u8],
    ) -> Result<Vec<u8>, AppError> {
        let mut nonce = [0; NONCE_LENGTH];
        OsRng.fill_bytes(&mut nonce);
        let payload = Payload {
            msg: plaintext,
            aad: &self.bound_header(),
        };
        let ciphertext = cipher(key)
            .encrypt(Nonce::from_slice(&nonce), payload)
            .map_err(|error| error.to_string())?;
        Ok([
            self.header().as_slice(),
            salt.as_slice(),
            &nonce,
            &ciphertext,
        ]
        .concat())
    }
}

/// Шифр с этим ключом.
fn cipher(key: &Key) -> Aes256Gcm {
    Aes256Gcm::new((&**key).into())
}

/// Случайная соль для нового пароля.
pub(crate) fn new_salt() -> Salt {
    let mut salt = [0; SALT_LENGTH];
    OsRng.fill_bytes(&mut salt);
    salt
}

/// Ключ шифрования из пароля. Работает долго нарочно: подбор обходится дорого.
pub(crate) fn derive_key(password: &str, salt: &Salt) -> Result<Key, AppError> {
    let mut key = Zeroizing::new([0; KEY_LENGTH]);
    Params::new(64 * 1024, 3, 1, Some(KEY_LENGTH))
        .and_then(|params| {
            Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(
                password.as_bytes(),
                salt,
                &mut *key,
            )
        })
        .map_err(|error| format!("Could not derive the encryption key: {error}"))?;
    Ok(key)
}

/// Заменяет файл целиком: новый пишется рядом, проверяется `check` и встаёт на
/// место переименованием. До этого прежний не трогают, поэтому сбой в любой момент
/// оставляет один из двух.
pub(crate) fn replace_file(
    path: &Path,
    bytes: &[u8],
    check: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = path.with_file_name(format!(".{name}.{}.tmp", Uuid::new_v4()));
    let written = write_private(&temporary, bytes)
        .and_then(|()| check(&temporary))
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        // Недописанный файл никому не нужен, а важна здесь первая ошибка.
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// Создаёт файл, который прочтёт только его владелец, и ждёт, пока он окажется
/// на диске: иначе после сбоя питания на месте прежнего файла остался бы пустой.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Format = Format {
        magic: b"ONE",
        version: 1,
        bound: true,
    };
    const TWO: Format = Format {
        magic: b"TWO",
        version: 1,
        bound: true,
    };

    /// Содержимое нельзя выдать за файл другого вида, а начало — подменить.
    #[test]
    fn the_content_belongs_to_its_kind_of_file() {
        let (salt, key) = (new_salt(), Zeroizing::new([7; KEY_LENGTH]));
        let bytes = ONE.seal(&key, &salt, b"content").unwrap();
        let opened = ONE.open(&ONE.parse(&bytes).unwrap(), &key).unwrap();
        assert_eq!(opened.as_slice(), b"content");
        assert_eq!(TWO.parse(&bytes).unwrap_err(), Unreadable::Foreign);
        let moved = [b"TWO".as_slice(), &bytes[3..]].concat();
        assert!(TWO.open(&TWO.parse(&moved).unwrap(), &key).is_none());
    }

    /// Файл, который не прошёл проверку, на место прежнего не встаёт.
    #[test]
    fn a_file_that_fails_the_check_replaces_nothing() {
        let folder = std::env::temp_dir().join(format!("sbx-sealed-{}", Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("file");
        replace_file(&path, b"old", |_| Ok(())).unwrap();
        let refused = replace_file(&path, b"new", |written| {
            assert_eq!(fs::read(written)?, b"new");
            Err(std::io::Error::other("a test refusal"))
        });
        let (kept, left) = (
            fs::read(&path).unwrap(),
            fs::read_dir(&folder).unwrap().count(),
        );
        fs::remove_dir_all(&folder).unwrap();
        assert!(refused.is_err());
        assert_eq!((kept.as_slice(), left), (b"old".as_slice(), 1));
    }
}
