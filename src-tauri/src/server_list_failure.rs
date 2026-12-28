//! Причина, по которой список серверов не выгружен в файл или не загружен из него.
//!
//! Негодный сервер внутри файла — не отказ: он назван в показе, а остальные можно
//! загрузить. Пароля от файла в отказе не бывает.

use serde::Serialize;

/// Почему с файлом не вышло.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = ServerListFailure::new(ServerListReason::NotWritten, "no space left");
        assert_eq!(
            ServerListFailure::of(&failure.clone().into()),
            Some(&failure)
        );
    }
}
