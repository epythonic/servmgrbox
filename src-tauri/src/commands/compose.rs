//! Проекты Compose.

use crate::app_state::AppState;
use crate::compose::{
    ComposeActionRequest, ComposeList, ComposeOutcome, ComposeProfile, ComposeSearch, ComposeTarget,
};
use crate::{compose, AppError};
use tauri::State;

/// Запущенные проекты Compose с состоянием служб.
#[tauri::command]
pub(crate) fn list_compose_projects(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ComposeList, AppError> {
    compose::projects::list_projects(&state.store, &server_id, operation_id.as_deref())
}

/// Файлы Compose на диске сервера.
#[tauri::command]
pub(crate) fn find_compose_files(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ComposeSearch, AppError> {
    compose::files::find_files(&state.store, &server_id, operation_id.as_deref())
}

/// Службы из файлов проекта Compose и что изменит их применение.
#[tauri::command]
pub(crate) fn read_compose_project(
    state: State<'_, AppState>,
    server_id: String,
    target: ComposeTarget,
    operation_id: Option<String>,
) -> Result<ComposeProfile, AppError> {
    compose::profile::read_profile(&state.store, &server_id, &target, operation_id.as_deref())
}

/// Действие с проектом Compose или его службой; возвращает, чем оно кончилось.
#[tauri::command]
pub(crate) fn run_compose_action(
    state: State<'_, AppState>,
    server_id: String,
    request: ComposeActionRequest,
    operation_id: Option<String>,
) -> Result<ComposeOutcome, AppError> {
    compose::actions::run_action(&state.store, &server_id, &request, operation_id.as_deref())
}
