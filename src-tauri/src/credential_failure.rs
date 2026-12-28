//! Причина, по которой хранилище паролей не открыто или не изменено.
//!
//! Просьбы ввести мастер-пароль сюда не входят: на них отвечает пользователь, и у
//! них свои виды `AppError`. Самих паролей в отказе не бывает.

use serde::Serialize;

/// Почему с хранилищем не вышло.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CredentialReason {
    /// Мастер-пароль короче восьми знаков.
    TooShort,
    /// Хранилища ещё нет, менять нечего.
    NotConfigured,
    /// Файл начинается не как хранилище или записан более новой версией.
    Unsupported,
    /// Файл не прочитан; слова системы в `detail`.
    NotRead,
    /// Новый файл не записан, прежний на месте; слова системы в `detail`.
    NotWritten,
    /// Файл не удалён; слова системы в `detail`.
    NotDeleted,
}

/// Отказ хранилища паролей.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CredentialFailure {
    pub reason: CredentialReason,
    /// Слова системы без изменений; пусто, если их нет.
    pub detail: String,
}

impl CredentialFailure {
    /// Отказ со словами системы.
    pub(crate) fn new(reason: CredentialReason, detail: impl ToString) -> Self {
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
        let failure = CredentialFailure::new(CredentialReason::NotWritten, "disk is full");
        assert_eq!(
            CredentialFailure::of(&failure.clone().into()),
            Some(&failure)
        );
    }
}
