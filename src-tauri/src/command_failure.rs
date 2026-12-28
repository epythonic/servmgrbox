//! Причина, по которой сохранённая команда не записана или не запускалась.
//!
//! Причину назначает приложение: по проверке полей, по пробе прав или по слову
//! своего скрипта. Код, с которым закончилась сама команда, — не отказ, а исход
//! (`models::CommandOutcome`).

use serde::Serialize;

/// Почему команда не записана или не запускалась.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CommandField {
    Name,
    Command,
}

/// Отказ сохранить или запустить команду.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
            detail: detail.trim().to_string(),
        }
    }

    /// Отказ из-за поля формы.
    pub(crate) fn field(reason: CommandReason, field: CommandField) -> Self {
        Self {
            field: Some(field),
            ..Self::new(reason, "")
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
        let failure = CommandFailure::new(CommandReason::NeedsRoot, " no\n");
        assert_eq!(failure.detail, "no");
        assert_eq!(CommandFailure::of(&failure.clone().into()), Some(&failure));
        assert_eq!(CommandFailure::of(&"no".into()), None);
    }
}
