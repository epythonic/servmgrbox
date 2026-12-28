//! Раздел «Обновления безопасности»: какие исправления ждут установки, можно ли
//! верить ответу «их нет», ставятся ли они сами и действуют ли установленные.
//!
//! Пакеты этот раздел не меняет: это делают «Пакеты» по плану. Здесь меняется
//! только настройка автоматических обновлений APT.

mod allowed;
mod auto;
#[cfg(test)]
mod live_tests;
mod models;
mod outdated;
mod state;

pub(crate) use self::models::*;
use crate::server_call::ServerCall;
use crate::ssh::with_client;
use crate::AppError;

/// Читает состояние защиты. Ничего не меняет, root не нужен.
pub(crate) fn state(call: &ServerCall) -> Result<SecurityState, AppError> {
    with_client(call, |client, _| state::read(client))
}

/// Ищет программы, которые работают с заменёнными файлами. От root, если он
/// доступен; иначе видны только процессы пользователя соединения, и ответ это
/// говорит.
pub(crate) fn outdated(call: &ServerCall) -> Result<OutdatedPrograms, AppError> {
    with_client(call, |client, profile| {
        outdated::read(client, profile, &call.store)
    })
}

/// Включает или выключает автоматические обновления APT и читает, что вышло.
pub(crate) fn set_auto_updates(
    call: &ServerCall,
    enabled: bool,
) -> Result<AutoUpdatesOutcome, AppError> {
    with_client(call, |client, profile| {
        auto::set(client, profile, &call.store, enabled)
    })
}
