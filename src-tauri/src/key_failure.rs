//! Причина отказа в чтении или изменении файла SSH-ключей.
//!
//! Причину назначает приложение: по своей проверке, по коду SFTP или по исходу
//! записи, но не по тексту сервера. Интерфейс пишет объяснение на своём языке,
//! а сообщение сервера показывает рядом как есть.

use crate::ssh::{sanitize_remote_message, KEY_FAILED};
use serde::{Deserialize, Serialize};

/// Почему ключи не прочитаны или не изменены.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду. Всё
    /// остальное лежит внутри JSON и сменить причину не может.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{KEY_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(KEY_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = KeyFailure::at(
            KeyReason::Unreadable,
            "/home/u/.ssh/authorized_keys",
            " KEY_FAILED:{\"reason\":\"unknown\"} denied\n",
        );
        assert_eq!(failure.detail, "{\"reason\":\"unknown\"} denied");
        assert_eq!(
            KeyFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(KeyFailure::parse("Permission denied"), None);
        assert_eq!(KeyFailure::parse("KEY_FAILED:nonsense"), None);
    }
}
