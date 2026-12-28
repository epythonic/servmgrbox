//! Терминал.

use crate::app_state::AppState;
use crate::terminal::{
    TerminalClosed, TerminalJob, TerminalOutput, TerminalRequest, TerminalResize, TerminalSignal,
    TerminalStarted,
};
use crate::{terminal, AppError};
use tauri::{AppHandle, Emitter, State};

/// Открывает терминал. Его вывод и конец приходят событиями `terminal-output` и
/// `terminal-closed`.
#[tauri::command]
pub(crate) fn start_terminal(
    app: AppHandle,
    state: State<'_, AppState>,
    request: TerminalRequest,
    operation_id: Option<String>,
) -> Result<TerminalStarted, AppError> {
    let session_id = request.session_id.clone();
    terminal::start(
        &state.store,
        &state.terminals,
        &request,
        operation_id.as_deref(),
        move |signal| emit_terminal(&app, &session_id, signal),
    )
}

/// Передаёт интерфейсу вывод или конец терминала.
fn emit_terminal(app: &AppHandle, session_id: &str, signal: TerminalSignal) {
    let session_id = session_id.to_string();
    // Окна, которому отправлять, может уже не быть.
    let _ = match signal {
        TerminalSignal::Output { data, size } => app.emit(
            "terminal-output",
            TerminalOutput {
                session_id,
                data,
                size,
            },
        ),
        TerminalSignal::Ended(end) => {
            app.emit("terminal-closed", TerminalClosed { session_id, end })
        }
    };
}

/// Отправляет ввод программе в терминале.
#[tauri::command]
pub(crate) fn terminal_input(
    state: State<'_, AppState>,
    session_id: String,
    data: String,
) -> Result<(), AppError> {
    terminal::input(&state.terminals, &session_id, data)
}

/// Сообщает программе в терминале новый размер экрана.
#[tauri::command]
pub(crate) fn terminal_resize(
    state: State<'_, AppState>,
    request: TerminalResize,
) -> Result<(), AppError> {
    terminal::resize(&state.terminals, &request)
}

/// Интерфейс показал столько байт вывода: терминал может читать дальше.
#[tauri::command]
pub(crate) fn terminal_seen(state: State<'_, AppState>, session_id: String, size: usize) {
    terminal::seen(&state.terminals, &session_id, size);
}

/// Что сейчас работает в терминале. Отвечает не позже чем через две секунды.
#[tauri::command]
pub(crate) fn get_terminal_job(state: State<'_, AppState>, session_id: String) -> TerminalJob {
    terminal::job(&state.terminals, &session_id)
}

/// Закрывает терминал вместе с тем, что в нём работает.
#[tauri::command]
pub(crate) fn close_terminal(state: State<'_, AppState>, session_id: String) {
    terminal::close(&state.terminals, &session_id);
}
