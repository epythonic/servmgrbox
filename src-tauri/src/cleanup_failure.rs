//! Причина, по которой очистка не выполнена или размеры не прочитаны.
//!
//! Причину назначает приложение: по словам своего скрипта или по пробе прав, но не
//! по тексту программ сервера. Очистка, которая ничего не освободила, — не отказ,
//! а исход (`models::CleanupOutcome`).

use crate::ssh::{sanitize_remote_message, CLEANUP_FAILED};
use crate::sudo::RootGap;
use serde::{Deserialize, Serialize};

/// Почему очистки не было.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CleanupReason {
    /// Работает менеджер пакетов; его имя в `detail`.
    Busy,
    /// Того, что чистится, на сервере больше нет.
    Absent,
    /// Docker и Podman недоступны; их ответ в `detail`.
    Unavailable,
    /// Сколько оставить журнала, задано неверно.
    BadKeep,
    /// Прав root нет; ответ sudo в `detail`.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Программа ответила ошибкой; она в `detail`.
    Failed,
}

/// Отказ в очистке.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CleanupFailure {
    pub reason: CleanupReason,
    /// Слова сервера без изменений; пусто, если их нет.
    pub detail: String,
}

impl CleanupFailure {
    /// Отказ со словами сервера.
    pub(crate) fn new(reason: CleanupReason, detail: &str) -> Self {
        Self {
            reason,
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Отказ из-за того, что root недоступен.
    pub(crate) fn from_gap(gap: RootGap) -> Self {
        match gap {
            RootGap::NeedsRoot(detail) => Self::new(CleanupReason::NeedsRoot, &detail),
            RootGap::PasswordMissing => Self::new(CleanupReason::PasswordMissing, ""),
            RootGap::PasswordRejected => Self::new(CleanupReason::PasswordRejected, ""),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{CLEANUP_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(CLEANUP_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = CleanupFailure::new(CleanupReason::Busy, " apt-get\n");
        assert_eq!(failure.detail, "apt-get");
        assert_eq!(
            CleanupFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(CleanupFailure::parse("E: no"), None);
        assert_eq!(
            CleanupFailure::from_gap(RootGap::PasswordRejected).reason,
            CleanupReason::PasswordRejected
        );
    }
}
