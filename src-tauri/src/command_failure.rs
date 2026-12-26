//! Причина, по которой сохранённая команда не записана или не запускалась.
//!
//! Причину назначает приложение: по проверке полей, по пробе прав или по слову
//! своего скрипта. Код, с которым закончилась сама команда, — не отказ, а исход
//! (`models::CommandOutcome`).

use crate::ssh::{sanitize_remote_message, COMMAND_FAILED};
use serde::{Deserialize, Serialize};

/// Почему команда не записана или не запускалась.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CommandReason {
    /// Поле формы пустое.
    Empty,
    /// Имя или текст длиннее, чем приложение хранит и отправляет.
    TooLong,
    /// В тексте есть управляющий знак, которого не бывает в командах.
    BadText,
    /// Прав root нет; ответ sudo в `detail`.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// На сервере нет `setsid`: остановить команду было бы нечем.
    NoSetsid,
    /// Сервер не запустил даже обёртку; его слова в `detail`.
    NotStarted,
}

/// Поле формы, к которому относится отказ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CommandField {
    Name,
    Command,
}

/// Отказ сохранить или запустить команду.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommandFailure {
    pub reason: CommandReason,
    /// Поле, которое надо исправить; `None`, если дело не в форме.
    pub field: Option<CommandField>,
    /// Сообщение сервера без изменений; пусто, если его нет.
    pub detail: String,
}

impl CommandFailure {
    /// Отказ с сообщением сервера.
    pub(crate) fn new(reason: CommandReason, detail: &str) -> Self {
        Self {
            reason,
            field: None,
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Отказ из-за поля формы.
    pub(crate) fn field(reason: CommandReason, field: CommandField) -> Self {
        Self {
            field: Some(field),
            ..Self::new(reason, "")
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{COMMAND_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(COMMAND_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = CommandFailure::new(CommandReason::NeedsRoot, " COMMAND_FAILED:no\n");
        // Свою пометку из чужого текста приложение убирает.
        assert_eq!(failure.detail, "no");
        assert_eq!(
            CommandFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(CommandFailure::parse("sudo: no"), None);
        assert_eq!(CommandFailure::parse("COMMAND_FAILED:nonsense"), None);
    }
}
