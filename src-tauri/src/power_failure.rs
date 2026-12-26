//! Причина, по которой перезагрузка или выключение не назначены, не отменены или
//! не начаты.
//!
//! Причину назначает приложение: по словам своего скрипта или по пробе прав, но не
//! по тексту программ сервера. Действие, после начала которого связь пропала, —
//! не отказ, а исход (`models::PowerOutcome`).

use crate::ssh::{sanitize_remote_message, POWER_FAILED};
use crate::sudo::RootGap;
use serde::{Deserialize, Serialize};

/// Почему на сервере ничего не изменилось.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PowerReason {
    /// Работает менеджер пакетов; его имя в `detail`.
    Busy,
    /// Перезагрузка или выключение уже назначены.
    Occupied,
    /// Назначено не то, что было показано.
    Changed,
    /// Держать срок на сервере нечем.
    NoTimer,
    /// Сервер отказал: какая-то программа просит его не выключать.
    Held,
    /// После перезагрузки доступ, скорее всего, пропадёт, а согласия на это нет.
    AccessAtRisk,
    /// Срок вне допустимых пределов.
    BadDelay,
    /// Прав root нет; ответ sudo в `detail`.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Сервер ответил ошибкой; она в `detail`.
    Failed,
}

/// Отказ в действии с питанием сервера.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PowerFailure {
    pub reason: PowerReason,
    /// Слова сервера без изменений; пусто, если их нет.
    pub detail: String,
}

impl PowerFailure {
    /// Отказ со словами сервера.
    pub(crate) fn new(reason: PowerReason, detail: &str) -> Self {
        Self {
            reason,
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Отказ из-за того, что root недоступен.
    pub(crate) fn from_gap(gap: RootGap) -> Self {
        match gap {
            RootGap::NeedsRoot(detail) => Self::new(PowerReason::NeedsRoot, &detail),
            RootGap::PasswordMissing => Self::new(PowerReason::PasswordMissing, ""),
            RootGap::PasswordRejected => Self::new(PowerReason::PasswordRejected, ""),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{POWER_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(POWER_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = PowerFailure::new(PowerReason::Failed, " POWER_FAILED:no\n");
        assert_eq!(failure.detail, "no");
        assert_eq!(
            PowerFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(PowerFailure::parse("Call failed: Access denied"), None);
        assert_eq!(
            PowerFailure::from_gap(RootGap::PasswordMissing).reason,
            PowerReason::PasswordMissing
        );
    }
}
