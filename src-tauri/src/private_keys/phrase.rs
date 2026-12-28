//! Подходит ли фраза к закрытому ключу. Узнаётся на этом компьютере: неверную
//! фразу нельзя проверять входом, потому что неудачи сервер считает.

use super::read;
use ssh_key::PrivateKey;
use std::path::Path;

/// Что стало известно о фразе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PhraseCheck {
    Fits,
    Wrong,
    /// Проверить нечем: файл старого вида, прочитать его нельзя или шифр незнаком.
    Unknown,
}

/// Можно ли проверить фразу к этому ключу, не обращаясь к серверу.
pub(crate) fn can_check_phrase(path: &Path) -> bool {
    read(path).is_ok_and(|content| PrivateKey::from_openssh(content.as_slice()).is_ok())
}

/// Открывает ли фраза этот ключ. Само содержимое сразу стирается. Работает
/// заметное время: так устроена защита от перебора.
pub(crate) fn fits(path: &Path, phrase: &str) -> PhraseCheck {
    let Ok(content) = read(path) else {
        return PhraseCheck::Unknown;
    };
    let Ok(key) = PrivateKey::from_openssh(content.as_slice()) else {
        return PhraseCheck::Unknown;
    };
    match key.decrypt(phrase) {
        Ok(_) => PhraseCheck::Fits,
        Err(ssh_key::Error::Crypto) => PhraseCheck::Wrong,
        Err(_) => PhraseCheck::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Folder;
    use super::*;

    /// Фраза к ключам настоящей программы проверяется, а у старого вида о ней
    /// ничего не сказано.
    #[test]
    fn a_phrase_is_told_from_a_wrong_one() {
        let folder = Folder::new();
        for (name, arguments) in [
            ("ed25519", &["-t", "ed25519"][..]),
            ("ecdsa", &["-t", "ecdsa", "-b", "521"]),
            ("rsa", &["-t", "rsa", "-b", "2048"]),
            (
                "chacha",
                &["-t", "ed25519", "-Z", "chacha20-poly1305@openssh.com"],
            ),
        ] {
            let mut arguments = arguments.to_vec();
            arguments.extend(["-N", "secret фраза"]);
            folder.keygen(name, &arguments);
            let path = folder.0.join(name);
            assert_eq!(fits(&path, "secret фраза"), PhraseCheck::Fits, "{name}");
            assert_eq!(fits(&path, "secret"), PhraseCheck::Wrong, "{name}");
            assert!(can_check_phrase(&path), "{name}");
        }
        folder.keygen(
            "old",
            &["-t", "rsa", "-b", "2048", "-m", "PEM", "-N", "secret"],
        );
        for name in ["old", "absent"] {
            let path = folder.0.join(name);
            assert_eq!(fits(&path, "secret"), PhraseCheck::Unknown, "{name}");
            assert!(!can_check_phrase(&path), "{name}");
        }
    }
}
