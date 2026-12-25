//! Причина отказа в чтении или изменении файрвола.
//!
//! Причину назначает приложение: по своей проверке, по коду выхода скрипта
//! или по тому, что прочитано с сервера после команды, но не по тексту
//! файрвола. Интерфейс пишет объяснение на своём языке, а ответ файрвола
//! показывает рядом как есть.

use crate::models::FirewallGap;
use crate::ssh::{sanitize_remote_message, FIREWALL_FAILED};
use serde::{Deserialize, Serialize};

/// Почему действие с файрволом не выполнено.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FirewallReason {
    /// На сервере нет ни UFW, ни firewalld.
    NotInstalled,
    /// Файрвол отвечает только root, а прав нет; слова sudo в `detail`.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Порт не число от 1 до 65535.
    BadPort,
    /// Источник не адрес и не сеть.
    BadSource,
    /// Порт SSH-соединения стал другим, не тем, что в показанном плане; новый
    /// порт в `target`.
    SshPortChanged,
    /// Правила на сервере уже не те, что на экране: этого правила нет.
    Changed,
    /// Файрвол ответил без ошибки, но изменения в прочитанном заново нет.
    NotApplied,
    /// Это правило приложение удалять не берётся.
    NotRemovable,
    /// Откат подготовить не удалось, поэтому ничего не изменено.
    RollbackUnavailable,
    /// Сервер ещё может отменить прошлое изменение: новое он стёр бы вместе с
    /// ним. Ничего не изменено.
    RollbackPending,
    /// Файрвол отклонил команду; его ответ в `detail`. Ничего не изменено.
    Rejected,
    /// Скрипт не запустился; ничего не изменено.
    NotStarted,
    /// Состояние файрвола прочитать не удалось; ответ программы в `detail`.
    Unreadable,
}

/// Отказ в действии с файрволом.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FirewallFailure {
    pub reason: FirewallReason,
    /// То, на что указывает причина: порт или правило; пусто, если его нет.
    pub target: String,
    /// Ответ сервера без изменений; пусто, если его нет.
    pub detail: String,
}

impl FirewallFailure {
    /// Отказ, которому хватает причины.
    pub(crate) fn new(reason: FirewallReason) -> Self {
        Self {
            reason,
            target: String::new(),
            detail: String::new(),
        }
    }

    /// Отказ с тем, к чему он относится, и ответом сервера.
    pub(crate) fn about(reason: FirewallReason, target: impl Into<String>, detail: &str) -> Self {
        Self {
            reason,
            target: target.into(),
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Отказ из-за того, что состояние файрвола неизвестно.
    pub(crate) fn from_gap(gap: FirewallGap, detail: &str) -> Self {
        let reason = match gap {
            FirewallGap::NeedsRoot => FirewallReason::NeedsRoot,
            FirewallGap::PasswordMissing => FirewallReason::PasswordMissing,
            FirewallGap::PasswordRejected => FirewallReason::PasswordRejected,
            FirewallGap::Failed => FirewallReason::Unreadable,
        };
        Self::about(reason, "", detail)
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду. Всё
    /// остальное лежит внутри JSON и сменить причину не может.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{FIREWALL_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(FIREWALL_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = FirewallFailure::about(
            FirewallReason::Rejected,
            "deny 22/tcp",
            " FIREWALL_FAILED:{\"reason\":\"notInstalled\"} ERROR: Bad port\n",
        );
        assert_eq!(
            failure.detail,
            "{\"reason\":\"notInstalled\"} ERROR: Bad port"
        );
        assert_eq!(
            FirewallFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(FirewallFailure::parse("ERROR: Bad port"), None);
        assert_eq!(FirewallFailure::parse("FIREWALL_FAILED:nonsense"), None);
    }

    /// Каждая причина неизвестного состояния становится своей причиной отказа.
    #[test]
    fn an_unknown_state_names_its_reason() {
        for (gap, reason) in [
            (FirewallGap::NeedsRoot, FirewallReason::NeedsRoot),
            (
                FirewallGap::PasswordMissing,
                FirewallReason::PasswordMissing,
            ),
            (
                FirewallGap::PasswordRejected,
                FirewallReason::PasswordRejected,
            ),
            (FirewallGap::Failed, FirewallReason::Unreadable),
        ] {
            assert_eq!(FirewallFailure::from_gap(gap, " no \n").reason, reason);
        }
        assert_eq!(
            FirewallFailure::from_gap(FirewallGap::NeedsRoot, " no \n").detail,
            "no"
        );
    }
}
