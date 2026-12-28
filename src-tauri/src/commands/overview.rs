//! Обзор сервера и центр проблем.

use crate::app_state::AppState;
use crate::models::ProblemLevel;
use crate::overview::ServerOverview;
use crate::problems::{HiddenProblem, ProblemPart, ProblemSignals};
use crate::server_call::ServerCall;
use crate::{overview, problems, AppError};
use tauri::State;

/// Часть признаков, по которым видно, что с сервером не так. Идёт по расписанию
/// и от root ничего не выполняет.
#[tauri::command]
pub(crate) fn read_problem_signals(
    call: ServerCall,
    part: ProblemPart,
) -> Result<ProblemSignals, AppError> {
    problems::read(&call, part)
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

/// Обзор сервера одним ответом для экрана «Обзор».
#[tauri::command]
pub(crate) fn get_overview(call: ServerCall) -> Result<ServerOverview, AppError> {
    overview::overview(&call)
}
