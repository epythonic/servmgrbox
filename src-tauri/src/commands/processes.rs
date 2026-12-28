//! Процессы.

use crate::processes::{ProcessDetails, ProcessList, SignalOutcome};
use crate::server_call::ServerCall;
use crate::{processes, AppError};

/// Все процессы сервера. С `twice` счётчики процессора читаются дважды с паузой
/// в полсекунды: нагрузку тогда видно сразу, без следующего чтения.
#[tauri::command]
pub(crate) fn list_processes(call: ServerCall, twice: bool) -> Result<ProcessList, AppError> {
    processes::list(&call, twice)
}

/// Команда, папка и служба одного процесса.
#[tauri::command]
pub(crate) fn read_process(
    call: ServerCall,
    pid: u32,
    started_ticks: u64,
) -> Result<ProcessDetails, AppError> {
    processes::read(&call, pid, started_ticks)
}

/// Завершает процесс: просьбой TERM или, с `force`, силой KILL. Отвечает, чем
/// это кончилось.
#[tauri::command]
pub(crate) fn signal_process(
    call: ServerCall,
    pid: u32,
    started_ticks: u64,
    force: bool,
    access_loss_accepted: bool,
) -> Result<SignalOutcome, AppError> {
    processes::signal(
        &call,
        processes::Target { pid, started_ticks },
        force,
        access_loss_accepted,
    )
}
