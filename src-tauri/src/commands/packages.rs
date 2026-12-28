//! Пакеты.

use crate::app_state::AppState;
use crate::packages::{
    ListsRefresh, PackageChange, PackageDetails, PackageOutcome, PackagePlan, PackageSearch,
    PackageState,
};
use crate::{packages, AppError};
use tauri::State;

/// Установленные пакеты, обновления и занятость менеджера.
#[tauri::command]
pub(crate) fn read_packages(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<PackageState, AppError> {
    packages::state(&state.store, &server_id, operation_id.as_deref())
}

/// Пакеты репозиториев, в имени которых есть текст запроса.
#[tauri::command]
pub(crate) fn search_packages(
    state: State<'_, AppState>,
    server_id: String,
    query: String,
    operation_id: Option<String>,
) -> Result<PackageSearch, AppError> {
    packages::search(&state.store, &server_id, &query, operation_id.as_deref())
}

/// Сведения о пакете.
#[tauri::command]
pub(crate) fn read_package(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    operation_id: Option<String>,
) -> Result<PackageDetails, AppError> {
    packages::details(&state.store, &server_id, &name, operation_id.as_deref())
}

/// План изменения пакетов для вопроса; ничего не меняет.
#[tauri::command]
pub(crate) fn plan_package_change(
    state: State<'_, AppState>,
    server_id: String,
    change: PackageChange,
    operation_id: Option<String>,
) -> Result<PackagePlan, AppError> {
    packages::plan(&state.store, &server_id, &change, operation_id.as_deref())
}

/// Изменяет пакеты, если план сервера состоит из тех же строк, что `lines`.
#[tauri::command]
pub(crate) fn run_package_change(
    state: State<'_, AppState>,
    server_id: String,
    change: PackageChange,
    lines: Vec<String>,
    operation_id: Option<String>,
) -> Result<PackageOutcome, AppError> {
    packages::change(
        &state.store,
        &server_id,
        &change,
        &lines,
        operation_id.as_deref(),
    )
}

/// Исход изменения, которого приложение не дождалось; только читает.
#[tauri::command]
pub(crate) fn check_package_change(
    state: State<'_, AppState>,
    server_id: String,
    change: PackageChange,
    plan: PackagePlan,
    operation_id: Option<String>,
) -> Result<PackageOutcome, AppError> {
    packages::check(
        &state.store,
        &server_id,
        &change,
        &plan,
        operation_id.as_deref(),
    )
}

/// Обновляет на сервере списки репозиториев.
#[tauri::command]
pub(crate) fn refresh_package_lists(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ListsRefresh, AppError> {
    packages::refresh(&state.store, &server_id, operation_id.as_deref())
}
