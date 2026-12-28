//! Задачи cron.

use crate::app_state::AppState;
use crate::cron_jobs::{CronAction, CronForecast, CronJobInput, CronList, CronWriteResult};
use crate::{cron_jobs, cron_schedule, AppError};
use tauri::State;

/// Задачи подключённого пользователя и системные задачи.
#[tauri::command]
pub(crate) fn list_cron_jobs(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<CronList, AppError> {
    cron_jobs::list(&state.store, &server_id, operation_id.as_deref())
}

/// Ближайшие запуски введённого расписания; к серверу не обращается.
#[tauri::command]
pub(crate) fn forecast_cron_schedule(
    schedule: String,
    program: cron_schedule::CronKind,
    clock: Option<String>,
    elapsed: u32,
) -> Result<CronForecast, AppError> {
    cron_jobs::forecast(&schedule, program, clock.as_deref(), elapsed)
}

/// Добавляет или изменяет задачу в личном crontab пользователя. Остальные
/// строки crontab не меняются; при расхождении с сервером ничего не пишется.
#[tauri::command]
pub(crate) fn save_cron_job(
    state: State<'_, AppState>,
    server_id: String,
    input: CronJobInput,
    operation_id: Option<String>,
) -> Result<CronWriteResult, AppError> {
    cron_jobs::save(&state.store, &server_id, &input, operation_id.as_deref())
}

/// Включает, отключает или удаляет задачу в личном crontab пользователя.
#[tauri::command]
pub(crate) fn run_cron_action(
    state: State<'_, AppState>,
    server_id: String,
    id: String,
    action: CronAction,
    operation_id: Option<String>,
) -> Result<CronWriteResult, AppError> {
    cron_jobs::run_action(
        &state.store,
        &server_id,
        &id,
        action,
        operation_id.as_deref(),
    )
}
