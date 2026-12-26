//! Причина, по которой хранилище паролей не открыто или не изменено.
//!
//! Просьбы ввести мастер-пароль сюда не входят: на них отвечает пользователь, и у
//! них свои виды `AppError`. Самих паролей в отказе не бывает.

use crate::ssh::CREDENTIAL_FAILED;
use serde::{Deserialize, Serialize};

/// Почему с хранилищем не вышло.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{CREDENTIAL_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(CREDENTIAL_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = CredentialFailure::new(CredentialReason::NotWritten, "disk is full");
        assert_eq!(
            CredentialFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(CredentialFailure::parse("disk is full"), None);
    }
}
