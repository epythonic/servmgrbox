//! Пакеты.

use crate::packages::{
    ListsRefresh, PackageChange, PackageDetails, PackageOutcome, PackagePlan, PackageSearch,
    PackageState,
};
use crate::server_call::ServerCall;
use crate::{packages, AppError};

/// Установленные пакеты, обновления и занятость менеджера.
#[tauri::command]
pub(crate) fn read_packages(call: ServerCall) -> Result<PackageState, AppError> {
    packages::state(&call)
}

/// Пакеты репозиториев, в имени которых есть текст запроса.
#[tauri::command]
pub(crate) fn search_packages(call: ServerCall, query: String) -> Result<PackageSearch, AppError> {
    packages::search(&call, &query)
}

/// Сведения о пакете.
#[tauri::command]
pub(crate) fn read_package(call: ServerCall, name: String) -> Result<PackageDetails, AppError> {
    packages::details(&call, &name)
}

/// План изменения пакетов для вопроса; ничего не меняет.
#[tauri::command]
pub(crate) fn plan_package_change(
    call: ServerCall,
    change: PackageChange,
) -> Result<PackagePlan, AppError> {
    packages::plan(&call, &change)
}

/// Изменяет пакеты, если план сервера состоит из тех же строк, что `lines`.
#[tauri::command]
pub(crate) fn run_package_change(
    call: ServerCall,
    change: PackageChange,
    lines: Vec<String>,
) -> Result<PackageOutcome, AppError> {
    packages::change(&call, &change, &lines)
}

/// Исход изменения, которого приложение не дождалось; только читает.
#[tauri::command]
pub(crate) fn check_package_change(
    call: ServerCall,
    change: PackageChange,
    plan: PackagePlan,
) -> Result<PackageOutcome, AppError> {
    packages::check(&call, &change, &plan)
}

/// Обновляет на сервере списки репозиториев.
#[tauri::command]
pub(crate) fn refresh_package_lists(call: ServerCall) -> Result<ListsRefresh, AppError> {
    packages::refresh(&call)
}
