//! Диски.

use crate::app_state::AppState;
use crate::disk::{ContainerDiskUsage, MeasureOutcome};
use crate::file_systems::FileSystem;
use crate::{disk, AppError};
use tauri::State;

/// Файловые системы сервера; каждая названа один раз.
#[tauri::command]
pub(crate) fn list_file_systems(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<Vec<FileSystem>, AppError> {
    disk::list(&state.store, &server_id, operation_id.as_deref())
}

/// Обходит папку сервера и называет самое большое в ней. Идёт минутами; отмена
/// операции останавливает обход на сервере.
#[tauri::command]
pub(crate) fn measure_folder(
    state: State<'_, AppState>,
    server_id: String,
    folder: String,
    expected_bytes: u64,
    operation_id: Option<String>,
) -> Result<MeasureOutcome, AppError> {
    disk::measure(
        &state.store,
        &server_id,
        &folder,
        expected_bytes,
        operation_id.as_deref(),
    )
}

/// Место, занятое образами, контейнерами, томами и кэшем сборки.
#[tauri::command]
pub(crate) fn get_container_disk_usage(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ContainerDiskUsage, AppError> {
    disk::container_usage(&state.store, &server_id, operation_id.as_deref())
}
