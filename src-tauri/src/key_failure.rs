//! Причина отказа в чтении или изменении файла SSH-ключей.
//!
//! Причину назначает приложение: по своей проверке, по коду SFTP или по исходу
//! записи, но не по тексту сервера. Интерфейс пишет объяснение на своём языке,
//! а сообщение сервера показывает рядом как есть.

use serde::Serialize;

/// Почему ключи не прочитаны или не изменены.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum KeyReason {
    /// На открытый ключ текст не похож.
    NotAKey,
    /// Данные ключа повреждены: обычно скопированы не целиком.
    Truncated,
    /// В тексте несколько строк.
    SeveralLines,
    TooLong,
    /// Это закрытый ключ. Сам текст в отказ не попадает.
    PrivateKey,
    /// Это сертификат: в файле ключей sshd его не читает.
    Certificate,
    /// С такими параметрами sshd пропустит строку.
    BadOptions,
    /// Сервер не отдал файл ключей; путь в `target`.
    Unreadable,
    /// Файл больше, чем приложение готово править; путь в `target`.
    TooLarge,
    /// На сервере не хватило места.
    NoSpace,
    /// Писать в файл и в его каталог нельзя; путь в `target`.
    ReadOnly,
    /// Не хватает программы, без которой замена небезопасна.
    MissingTool,
    /// Записать не удалось, и файл прежний.
    NotWritten,
    /// Запись сорвалась, прежний файл возвращён; путь его копии в `target`.
    Restored,
    /// Запись сорвалась, и вернуть прежний файл не удалось; путь его копии в
    /// `target`.
    Damaged,
    /// Связь прервалась во время замены: исход неизвестен.
    Unknown,
}

/// Отказ в чтении или изменении файла ключей.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct KeyFailure {
    pub reason: KeyReason,
    /// Путь на сервере, на который указывает причина; пусто, если его нет.
    pub target: String,
    /// Сообщение сервера без изменений; пусто, если его нет.
    pub detail: String,
}

impl KeyFailure {
    /// Отказ, которому хватает причины.
    pub(crate) fn new(reason: KeyReason) -> Self {
        Self {
            reason,
            target: String::new(),
            detail: String::new(),
        }
    }

    /// Отказ, относящийся к пути на сервере, с его сообщением.
    pub(crate) fn at(reason: KeyReason, target: impl Into<String>, detail: &str) -> Self {
        Self {
            reason,
            target: target.into(),
            detail: detail.trim().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Слова сервера становятся подробностью, а отказ находится в ошибке
    /// целиком; текст отказом не считается.
    #[test]
    fn a_failure_keeps_the_words_of_the_server() {
        let failure = KeyFailure::at(
            KeyReason::Unreadable,
            "/home/u/.ssh/authorized_keys",
            " {\"reason\":\"unknown\"} denied\n",
        );
        assert_eq!(failure.detail, "{\"reason\":\"unknown\"} denied");
        assert_eq!(KeyFailure::of(&failure.clone().into()), Some(&failure));
        assert_eq!(KeyFailure::of(&failure.detail.clone().into()), None);
    }
}
