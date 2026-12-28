//! Обновления безопасности.

use crate::security::{AutoUpdatesOutcome, OutdatedPrograms, SecurityState};
use crate::server_call::ServerCall;
use crate::{security, AppError};

/// Какие исправления безопасности ждут и ставятся ли они сами.
#[tauri::command]
pub(crate) fn get_security_state(call: ServerCall) -> Result<SecurityState, AppError> {
    security::state(&call)
}

/// Какие программы работают с файлами, которые уже заменены обновлением.
#[tauri::command]
pub(crate) fn get_outdated_programs(call: ServerCall) -> Result<OutdatedPrograms, AppError> {
    security::outdated(&call)
}

/// Включает или выключает автоматические обновления. Нужен root.
#[tauri::command]
pub(crate) fn set_auto_updates(
    call: ServerCall,
    enabled: bool,
) -> Result<AutoUpdatesOutcome, AppError> {
    security::set_auto_updates(&call, enabled)
}
