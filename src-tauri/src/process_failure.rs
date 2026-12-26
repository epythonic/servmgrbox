//! Причина, по которой процесс не прочитан или не получил сигнала.
//!
//! Причину назначает приложение: по коду своего скрипта или по пробе прав, но не
//! по тексту сервера. Процесс, который сигнал получил и не закончился, — не
//! отказ, а исход (`models::SignalOutcome`).

use crate::ssh::{sanitize_remote_message, PROCESS_FAILED};
use serde::{Deserialize, Serialize};

/// Почему сигнал не отправлен.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{PROCESS_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(PROCESS_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = ProcessFailure::new(ProcessReason::Failed, " PROCESS_FAILED:no\n");
        // Свою пометку из чужого текста приложение убирает.
        assert_eq!(failure.detail, "no");
        assert_eq!(
            ProcessFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(ProcessFailure::parse("kill: no"), None);
    }
}
