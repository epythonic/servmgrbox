//! Причина, по которой терминал не открыт или не принял ввод.
//!
//! Сбой подключения сюда не входит: у него своя причина
//! (`ssh::ConnectionFailure`). Конец работавшего терминала — не отказ, а событие
//! (`models::SessionEnd`).

use serde::Serialize;

/// Почему терминала нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
            detail: detail.trim().to_string(),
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
        let failure = TerminalFailure::new(TerminalReason::Refused, " no pty\n");
        assert_eq!(failure.detail, "no pty");
        assert_eq!(TerminalFailure::of(&failure.clone().into()), Some(&failure));
    }
}
