//! Диски.

use crate::disk::{ContainerDiskUsage, MeasureOutcome};
use crate::file_systems::FileSystem;
use crate::server_call::ServerCall;
use crate::{disk, AppError};

/// Файловые системы сервера; каждая названа один раз.
#[tauri::command]
pub(crate) fn list_file_systems(call: ServerCall) -> Result<Vec<FileSystem>, AppError> {
    disk::list(&call)
}

/// Обходит папку сервера и называет самое большое в ней. Идёт минутами; отмена
/// операции останавливает обход на сервере.
#[tauri::command]
pub(crate) fn measure_folder(
    call: ServerCall,
    folder: String,
    expected_bytes: u64,
) -> Result<MeasureOutcome, AppError> {
    disk::measure(&call, &folder, expected_bytes)
}

/// Место, занятое образами, контейнерами, томами и кэшем сборки.
#[tauri::command]
pub(crate) fn get_container_disk_usage(call: ServerCall) -> Result<ContainerDiskUsage, AppError> {
    disk::container_usage(&call)
}
