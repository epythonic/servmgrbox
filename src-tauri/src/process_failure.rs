//! Причина, по которой процесс не прочитан или не получил сигнала.
//!
//! Причину назначает приложение: по коду своего скрипта или по пробе прав, но не
//! по тексту сервера. Процесс, который сигнал получил и не закончился, — не
//! отказ, а исход (`models::SignalOutcome`).

use serde::Serialize;

/// Почему сигнал не отправлен.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ProcessReason {
    /// Процесса уже нет; его номер мог достаться другому.
    Gone,
    /// Процесс уже завершён, запись уберёт его родитель.
    Zombie,
    /// PID 1: его конец — конец работы сервера.
    Init,
    /// Поток ядра: сигналов он не слушает.
    Kernel,
    /// Через процесс идёт подключение, а согласия потерять связь нет.
    CutsAccess,
    /// Прав root нет; ответ sudo в `detail`.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Сервер ответил ошибкой; она в `detail`.
    Failed,
}

/// Отказ в действии с процессом.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProcessFailure {
    pub reason: ProcessReason,
    /// Сообщение сервера без изменений; пусто, если его нет.
    pub detail: String,
}

impl ProcessFailure {
    /// Отказ с сообщением сервера.
    pub(crate) fn new(reason: ProcessReason, detail: &str) -> Self {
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

    /// Слова сервера становятся подробностью, а отказ находится в ошибке
    /// целиком; текст отказом не считается.
    #[test]
    fn a_failure_keeps_the_words_of_the_server() {
        let failure = ProcessFailure::new(ProcessReason::Failed, " no\n");
        assert_eq!(failure.detail, "no");
        assert_eq!(ProcessFailure::of(&failure.clone().into()), Some(&failure));
        assert_eq!(ProcessFailure::of(&"no".into()), None);
    }
}
