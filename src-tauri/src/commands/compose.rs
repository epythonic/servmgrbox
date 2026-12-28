//! Проекты Compose.

use crate::compose::{
    ComposeActionRequest, ComposeList, ComposeOutcome, ComposeProfile, ComposeSearch, ComposeTarget,
};
use crate::server_call::ServerCall;
use crate::{compose, AppError};

/// Запущенные проекты Compose с состоянием служб.
#[tauri::command]
pub(crate) fn list_compose_projects(call: ServerCall) -> Result<ComposeList, AppError> {
    compose::projects::list_projects(&call)
}

/// Файлы Compose на диске сервера.
#[tauri::command]
pub(crate) fn find_compose_files(call: ServerCall) -> Result<ComposeSearch, AppError> {
    compose::files::find_files(&call)
}

/// Службы из файлов проекта Compose и что изменит их применение.
#[tauri::command]
pub(crate) fn read_compose_project(
    call: ServerCall,
    target: ComposeTarget,
) -> Result<ComposeProfile, AppError> {
    compose::profile::read_profile(&call, &target)
}

/// Действие с проектом Compose или его службой; возвращает, чем оно кончилось.
#[tauri::command]
pub(crate) fn run_compose_action(
    call: ServerCall,
    request: ComposeActionRequest,
) -> Result<ComposeOutcome, AppError> {
    compose::actions::run_action(&call, &request)
}
