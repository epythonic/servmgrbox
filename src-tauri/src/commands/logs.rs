//! Журналы.

use crate::app_state::AppState;
use crate::log_stream::{
    LogOutput, LogSignal, LogStreamClosed, LogStreamRequest, LogStreamStarted,
};
use crate::logs::LogFiles;
use crate::{log_stream, logs, AppError};
use tauri::{AppHandle, Emitter, State};

/// Файлы журналов из `/var/log`, свежие первыми.
#[tauri::command]
pub(crate) fn get_log_files(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<LogFiles, AppError> {
    logs::log_files(&state.store, &server_id, operation_id.as_deref())
}

/// Начинает следить за журналом. Строки и конец приходят событиями.
#[tauri::command]
pub(crate) fn start_log_stream(
    app: AppHandle,
    state: State<'_, AppState>,
    request: LogStreamRequest,
    operation_id: Option<String>,
) -> Result<LogStreamStarted, AppError> {
    let session_id = request.session_id.clone();
    log_stream::start(
        &state.store,
        &state.log_streams,
        &request,
        operation_id.as_deref(),
        move |signal| emit_log(&app, &session_id, signal),
    )
}

/// Передаёт строки или конец слежения интерфейсу.
fn emit_log(app: &AppHandle, session_id: &str, signal: LogSignal) {
    let session_id = session_id.to_string();
    // Окна уже может не быть: тогда сообщать некому.
    let _ = match signal {
        LogSignal::Output { text, dropped } => app.emit(
            "log-stream-output",
            LogOutput {
                session_id,
                text,
                dropped,
            },
        ),
        LogSignal::Ended(end) => app.emit("log-stream-closed", LogStreamClosed { session_id, end }),
    };
}

/// Интерфейс показал прошлые строки: можно присылать следующие.
#[tauri::command]
pub(crate) fn log_stream_shown(state: State<'_, AppState>, session_id: String) {
    log_stream::shown(&state.log_streams, &session_id);
}

/// Заканчивает слежение; на сервере от него ничего не остаётся.
#[tauri::command]
pub(crate) fn close_log_stream(state: State<'_, AppState>, session_id: String) {
    log_stream::close(&state.log_streams, &session_id);
}
