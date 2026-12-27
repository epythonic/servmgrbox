//! Причина, по которой список серверов не выгружен в файл или не загружен из него.
//!
//! Негодный сервер внутри файла — не отказ: он назван в показе, а остальные можно
//! загрузить. Пароля от файла в отказе не бывает.

use crate::ssh::SERVER_LIST_FAILED;
use serde::{Deserialize, Serialize};

/// Почему с файлом не вышло.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ServerListReason {
    /// Пароль для нового файла короче восьми знаков.
    TooShort,
    /// Это не список серверов.
    NotList,
    /// Файл выгружен более новой версией приложения.
    TooNew,
    /// Файл или число серверов больше предела.
    TooLarge,
    /// Файл обрывается раньше содержимого: видно и без пароля.
    Damaged,
    /// Файл не открылся: пароль не тот или файл повреждён, шифр этого не различает.
    NotOpened,
    /// Файл изменился после того, как показали его содержимое.
    Changed,
    /// Файл не прочитан; слова системы в `detail`.
    NotRead,
    /// Файл не записан, прежний на месте; слова системы в `detail`.
    NotWritten,
}

/// Отказ выгрузить или загрузить список.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerListFailure {
    pub reason: ServerListReason,
    /// Слова системы без изменений; пусто, если их нет.
    pub detail: String,
}

impl ServerListFailure {
    /// Отказ со словами системы.
    pub(crate) fn new(reason: ServerListReason, detail: impl ToString) -> Self {
        Self {
            reason,
            detail: detail.to_string(),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{SERVER_LIST_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(SERVER_LIST_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = ServerListFailure::new(ServerListReason::NotWritten, "no space left");
        assert_eq!(
            ServerListFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(ServerListFailure::parse("no space left"), None);
    }
}
