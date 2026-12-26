//! Причина, по которой настройка автоматических обновлений не изменена.
//!
//! Причину назначает приложение: по словам своих скриптов или по пробе прав, но не
//! по тексту программ сервера. Настройка, которая записана, но не подействовала, —
//! не отказ, а исход (`models::AutoUpdatesOutcome`).

use crate::ssh::{sanitize_remote_message, SECURITY_FAILED};
use crate::sudo::RootGap;
use serde::{Deserialize, Serialize};

/// Почему ничего не изменено.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SecurityReason {
    /// На сервере не APT: включать нечего.
    Unsupported,
    /// Не установлена программа, которая ставит обновления.
    ProgramMissing,
    /// Файл настроек изменился, пока его правили.
    Changed,
    /// Прав root нет; ответ sudo в `detail`.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Файл не записан; почему — в `detail`.
    Failed,
}

/// Отказ в изменении настройки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SecurityFailure {
    pub reason: SecurityReason,
    /// Слова сервера без изменений; пусто, если их нет.
    pub detail: String,
}

impl SecurityFailure {
    /// Отказ со словами сервера.
    pub(crate) fn new(reason: SecurityReason, detail: &str) -> Self {
        Self {
            reason,
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Отказ из-за того, что root недоступен.
    pub(crate) fn from_gap(gap: RootGap) -> Self {
        match gap {
            RootGap::NeedsRoot(detail) => Self::new(SecurityReason::NeedsRoot, &detail),
            RootGap::PasswordMissing => Self::new(SecurityReason::PasswordMissing, ""),
            RootGap::PasswordRejected => Self::new(SecurityReason::PasswordRejected, ""),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{SECURITY_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(SECURITY_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = SecurityFailure::new(SecurityReason::Failed, " read-only\n");
        assert_eq!(failure.detail, "read-only");
        assert_eq!(
            SecurityFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(SecurityFailure::parse("E: no"), None);
        assert_eq!(
            SecurityFailure::from_gap(RootGap::PasswordMissing).reason,
            SecurityReason::PasswordMissing
        );
    }
}
