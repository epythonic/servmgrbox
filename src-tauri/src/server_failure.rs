//! Причина, по которой сервер не сохранён или не удалён. Относится только к
//! списку серверов на этом компьютере: отказы хранилища паролей и подключения
//! описаны в `credential_failure.rs` и `ssh.rs`.

use crate::ssh::SERVER_FAILED;
use serde::{Deserialize, Serialize};

/// Почему сервера нет или он прежний.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ServerReason {
    /// Поле формы пустое.
    Empty,
    /// Порт не от 1 до 65535.
    BadPort,
    /// На адрес или имя компьютера текст не похож.
    BadHost,
    /// Заметки длиннее предела.
    NotesTooLong,
    /// Поле карточки длиннее предела.
    TooLong,
    /// Это не день календаря.
    BadDate,
    /// День ещё не наступил.
    FutureDate,
    /// Путь через промежуточные серверы возвращается к этому же серверу.
    JumpCycle,
    /// Выбранного промежуточного сервера уже нет.
    JumpGone,
    /// Промежуточный сервер из того же файла загрузить нельзя, а без него этот не
    /// подключится. Бывает только при загрузке списка.
    JumpRefused,
    /// Изменяемого сервера уже нет.
    Gone,
    /// База не записана; её слова в `detail`.
    NotWritten,
}

/// Поле формы, к которому относится отказ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ServerField {
    Name,
    Host,
    Port,
    Username,
    KeyPath,
    AgentKey,
    JumpHost,
    Notes,
    Responsible,
    Hosting,
    BackupPlace,
    BackupCheckedOn,
    Caution,
}

/// Отказ сохранить или удалить сервер.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerFailure {
    pub reason: ServerReason,
    /// Поле, которое надо исправить; `None`, если дело не в форме.
    pub field: Option<ServerField>,
    /// Слова базы без изменений; пусто, если их нет.
    pub detail: String,
}

impl ServerFailure {
    /// Отказ из-за поля формы.
    pub(crate) fn field(reason: ServerReason, field: ServerField) -> Self {
        Self {
            reason,
            field: Some(field),
            detail: String::new(),
        }
    }

    /// Отказ, в котором поля формы не виноваты.
    pub(crate) fn new(reason: ServerReason, detail: impl ToString) -> Self {
        Self {
            reason,
            field: None,
            detail: detail.to_string(),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{SERVER_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(SERVER_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = ServerFailure::field(ServerReason::BadPort, ServerField::Port);
        assert_eq!(
            ServerFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(ServerFailure::parse("bad port"), None);
    }
}
