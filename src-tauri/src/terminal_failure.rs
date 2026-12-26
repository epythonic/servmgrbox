//! Причина, по которой терминал не открыт или не принял ввод.
//!
//! Сбой подключения сюда не входит: у него своя причина
//! (`ssh::ConnectionFailure`). Конец работавшего терминала — не отказ, а событие
//! (`models::TerminalEnd`).

use crate::ssh::{sanitize_remote_message, TERMINAL_FAILED};
use serde::{Deserialize, Serialize};

/// Почему терминала нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TerminalReason {
    /// Сервер отказал в терминале.
    Refused,
    /// Оболочка или команда не запустилась.
    NotStarted,
    /// Терминал уже закончился.
    Gone,
    /// Программа не читает ввод, и накопилось слишком много.
    InputFull,
}

/// Отказ терминала.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalFailure {
    pub reason: TerminalReason,
    /// Слова сервера без изменений; пусто, если их нет.
    pub detail: String,
}

impl TerminalFailure {
    /// Отказ со словами сервера.
    pub(crate) fn new(reason: TerminalReason, detail: &str) -> Self {
        Self {
            reason,
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{TERMINAL_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(TERMINAL_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = TerminalFailure::new(TerminalReason::Refused, " no pty\n");
        assert_eq!(failure.detail, "no pty");
        assert_eq!(
            TerminalFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(TerminalFailure::parse("PTY allocation failed"), None);
    }
}
