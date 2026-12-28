//! Процессы.

use crate::app_state::AppState;
use crate::processes::{ProcessDetails, ProcessList, SignalOutcome};
use crate::{processes, AppError};
use tauri::State;

/// Все процессы сервера. С `twice` счётчики процессора читаются дважды с паузой
/// в полсекунды: нагрузку тогда видно сразу, без следующего чтения.
#[tauri::command]
pub(crate) fn list_processes(
    state: State<'_, AppState>,
    server_id: String,
    twice: bool,
    operation_id: Option<String>,
) -> Result<ProcessList, AppError> {
    processes::list(&state.store, &server_id, twice, operation_id.as_deref())
}

/// Команда, папка и служба одного процесса.
#[tauri::command]
pub(crate) fn read_process(
    state: State<'_, AppState>,
    server_id: String,
    pid: u32,
    started_ticks: u64,
    operation_id: Option<String>,
) -> Result<ProcessDetails, AppError> {
    processes::read(
        &state.store,
        &server_id,
        pid,
        started_ticks,
        operation_id.as_deref(),
    )
}

/// Завершает процесс: просьбой TERM или, с `force`, силой KILL. Отвечает, чем
/// это кончилось.
#[tauri::command]
pub(crate) fn signal_process(
    state: State<'_, AppState>,
    server_id: String,
    pid: u32,
    started_ticks: u64,
    force: bool,
    access_loss_accepted: bool,
    operation_id: Option<String>,
) -> Result<SignalOutcome, AppError> {
    processes::signal(
        &state.store,
        &server_id,
        processes::Target { pid, started_ticks },
        force,
        access_loss_accepted,
        operation_id.as_deref(),
    )
}
