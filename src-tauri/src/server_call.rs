//! Обращение к серверу: кому оно адресовано, откуда берутся его данные и какая
//! операция интерфейса его ждёт.

use crate::storage::Store;

/// С чем раздел обращается к серверу. Команда получает его готовым из запроса
/// интерфейса (`commands.rs`), соединение по нему выбирает `ssh/pool.rs`.
#[derive(Clone)]
pub(crate) struct ServerCall {
    pub store: Store,
    pub server_id: String,
    /// Номер операции, по которому её можно отменить; `None` — отменить нельзя.
    pub operation_id: Option<String>,
}

/// Обращения тестов: в приложении их создаёт только запрос интерфейса.
#[cfg(test)]
impl ServerCall {
    /// Обращение вне операции.
    pub(crate) fn new(store: &Store, server_id: &str) -> Self {
        Self {
            store: store.clone(),
            server_id: server_id.to_string(),
            operation_id: None,
        }
    }

    /// То же обращение внутри операции с этим номером.
    pub(crate) fn within(mut self, operation_id: &str) -> Self {
        self.operation_id = Some(operation_id.to_string());
        self
    }
}
