//! Причина, по которой перезагрузка или выключение не назначены, не отменены или
//! не начаты.
//!
//! Причину назначает приложение: по словам своего скрипта или по пробе прав, но не
//! по тексту программ сервера. Действие, после начала которого связь пропала, —
//! не отказ, а исход (`models::PowerOutcome`).

use crate::sudo::RootGap;
use serde::Serialize;

/// Почему на сервере ничего не изменилось.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
            detail: detail.trim().to_string(),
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Слова сервера становятся подробностью, а отказ находится в ошибке
    /// целиком; текст отказом не считается.
    #[test]
    fn a_failure_keeps_the_words_of_the_server() {
        let failure = PowerFailure::new(PowerReason::Failed, " no\n");
        assert_eq!(failure.detail, "no");
        assert_eq!(PowerFailure::of(&failure.clone().into()), Some(&failure));
        assert_eq!(PowerFailure::of(&"no".into()), None);
        assert_eq!(
            PowerFailure::from_gap(RootGap::PasswordMissing).reason,
            PowerReason::PasswordMissing
        );
    }
}
