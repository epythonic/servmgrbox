//! Обзор сервера и центр проблем.

use crate::app_state::AppState;
use crate::models::{ProblemLevel, SummaryAddress};
use crate::overview::ServerOverview;
use crate::problems::{HiddenProblem, ProblemPart, ProblemSignals, ServerMessage};
use crate::server_call::ServerCall;
use crate::{overview, problems, AppError};
use tauri::{AppHandle, Emitter, State};

/// Часть признаков, по которым видно, что с сервером не так. Идёт по расписанию
/// и от root ничего не выполняет. `unattended` — окна не видно, и отвечать на
/// вопросы некому.
#[tauri::command]
pub(crate) fn read_problem_signals(
    call: ServerCall,
    part: ProblemPart,
    unattended: bool,
) -> Result<ProblemSignals, AppError> {
    problems::read(&call, part, unattended)
}

/// Просит слать событие `watch-pulse`, по которому серверы проверяются, пока окна
/// не видно, или больше не слать.
#[tauri::command]
pub(crate) fn set_watch_pulse(app: AppHandle, state: State<'_, AppState>, active: bool) {
    if active {
        state.pulse.start(move || {
            // Окна уже может не быть: тогда проверять некому.
            let _ = app.emit("watch-pulse", ());
        });
    } else {
        state.pulse.stop();
    }
}

/// Проблемы, которые пользователь скрыл, на всех серверах.
#[tauri::command]
pub(crate) fn get_hidden_problems(
    state: State<'_, AppState>,
) -> Result<Vec<HiddenProblem>, AppError> {
    problems::hidden::list(&state.store)
}

/// Скрывает проблему сервера с её уровнем; без уровня — возвращает.
#[tauri::command]
pub(crate) fn set_hidden_problem(
    state: State<'_, AppState>,
    server_id: String,
    problem: String,
    level: Option<ProblemLevel>,
) -> Result<(), AppError> {
    problems::hidden::set(&state.store, &server_id, &problem, level)
}

/// Сохранённые сообщения о серверах, новые впереди.
#[tauri::command]
pub(crate) fn get_server_messages(
    state: State<'_, AppState>,
) -> Result<Vec<ServerMessage>, AppError> {
    problems::messages::list(&state.store)
}

/// Записывает новое сообщение вместе с адресом сервера, с которого оно пришло.
#[tauri::command]
pub(crate) fn add_server_message(
    state: State<'_, AppState>,
    message: ServerMessage,
    address: Option<SummaryAddress>,
) -> Result<(), AppError> {
    problems::messages::add(&state.store, &message, address.as_ref())
}

/// Меняет записанное сообщение; стёртое не возвращает.
#[tauri::command]
pub(crate) fn change_server_message(
    state: State<'_, AppState>,
    message: ServerMessage,
) -> Result<(), AppError> {
    problems::messages::change(&state.store, &message)
}

/// Удаляет все сообщения.
#[tauri::command]
pub(crate) fn clear_server_messages(state: State<'_, AppState>) -> Result<(), AppError> {
    problems::messages::clear(&state.store)
}

/// Обзор сервера одним ответом для экрана «Обзор».
#[tauri::command]
pub(crate) fn get_overview(call: ServerCall) -> Result<ServerOverview, AppError> {
    overview::overview(&call)
}
