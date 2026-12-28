//! Обновления безопасности.

use crate::app_state::AppState;
use crate::security::{AutoUpdatesOutcome, OutdatedPrograms, SecurityState};
use crate::{security, AppError};
use tauri::State;

/// Какие исправления безопасности ждут и ставятся ли они сами.
#[tauri::command]
pub(crate) fn get_security_state(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<SecurityState, AppError> {
    security::state(&state.store, &server_id, operation_id.as_deref())
}

/// Какие программы работают с файлами, которые уже заменены обновлением.
#[tauri::command]
pub(crate) fn get_outdated_programs(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<OutdatedPrograms, AppError> {
    security::outdated(&state.store, &server_id, operation_id.as_deref())
}

/// Включает или выключает автоматические обновления. Нужен root.
#[tauri::command]
pub(crate) fn set_auto_updates(
    state: State<'_, AppState>,
    server_id: String,
    enabled: bool,
    operation_id: Option<String>,
) -> Result<AutoUpdatesOutcome, AppError> {
    security::set_auto_updates(&state.store, &server_id, enabled, operation_id.as_deref())
}
