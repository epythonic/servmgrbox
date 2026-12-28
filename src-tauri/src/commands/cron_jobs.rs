//! Задачи cron.

use crate::cron_jobs::{CronAction, CronForecast, CronJobInput, CronList, CronWriteResult};
use crate::server_call::ServerCall;
use crate::{cron_jobs, cron_schedule, AppError};

/// Задачи подключённого пользователя и системные задачи.
#[tauri::command]
pub(crate) fn list_cron_jobs(call: ServerCall) -> Result<CronList, AppError> {
    cron_jobs::list(&call)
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
    call: ServerCall,
    input: CronJobInput,
) -> Result<CronWriteResult, AppError> {
    cron_jobs::save(&call, &input)
}

/// Включает, отключает или удаляет задачу в личном crontab пользователя.
#[tauri::command]
pub(crate) fn run_cron_action(
    call: ServerCall,
    id: String,
    action: CronAction,
) -> Result<CronWriteResult, AppError> {
    cron_jobs::run_action(&call, &id, action)
}
