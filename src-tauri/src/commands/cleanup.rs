//! Готовые очистки.

use crate::app_state::AppState;
use crate::cleanup::{CleanupJob, CleanupOutcome, CleanupSizes};
use crate::{cleanup, AppError};
use tauri::State;

/// Сколько места могут освободить готовые очистки.
#[tauri::command]
pub(crate) fn get_cleanup_sizes(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<CleanupSizes, AppError> {
    cleanup::sizes(&state.store, &server_id, operation_id.as_deref())
}

/// Выполняет готовую очистку и измеряет, что она освободила.
#[tauri::command]
pub(crate) fn run_cleanup(
    state: State<'_, AppState>,
    server_id: String,
    job: CleanupJob,
    operation_id: Option<String>,
) -> Result<CleanupOutcome, AppError> {
    cleanup::run(&state.store, &server_id, &job, operation_id.as_deref())
}
