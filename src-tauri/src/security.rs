//! Раздел «Обновления безопасности»: какие исправления ждут установки, можно ли
//! верить ответу «их нет», ставятся ли они сами и действуют ли установленные.
//!
//! Пакеты этот раздел не меняет: это делают «Пакеты» по плану. Здесь меняется
//! только настройка автоматических обновлений APT.

mod allowed;
mod auto;
#[cfg(test)]
mod live_tests;
mod outdated;
mod state;

use crate::models::{AutoUpdatesOutcome, OutdatedPrograms, SecurityState};
use crate::ssh::with_client;
use crate::storage::Store;
use crate::AppError;

/// Читает состояние защиты. Ничего не меняет, root не нужен.
pub(crate) fn state(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<SecurityState, AppError> {
    with_client(store, server_id, operation_id, |client, _| {
        state::read(client)
    })
}

/// Ищет программы, которые работают с заменёнными файлами. От root, если он
/// доступен; иначе видны только процессы пользователя соединения, и ответ это
/// говорит.
pub(crate) fn outdated(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<OutdatedPrograms, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        outdated::read(client, profile, store)
    })
}

/// Включает или выключает автоматические обновления APT и читает, что вышло.
pub(crate) fn set_auto_updates(
    store: &Store,
    server_id: &str,
    enabled: bool,
    operation_id: Option<&str>,
) -> Result<AutoUpdatesOutcome, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        auto::set(client, profile, store, enabled)
    })
}
