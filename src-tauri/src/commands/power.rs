//! Перезагрузка и выключение.

use crate::app_state::AppState;
use crate::power::{AccessForecast, BootSign, PowerOutcome, PowerPlan, PowerRequest, PowerState};
use crate::{power, AppError};
use tauri::State;

/// Что назначено на сервере, что ему помешает и нужна ли перезагрузка.
#[tauri::command]
pub(crate) fn get_power_state(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<PowerState, AppError> {
    power::state(&state.store, &server_id, operation_id.as_deref())
}

/// Вернётся ли доступ к серверу после перезагрузки. Ничего не меняет, нужен root.
#[tauri::command]
pub(crate) fn check_access_after_reboot(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<AccessForecast, AppError> {
    power::forecast(&state.store, &server_id, operation_id.as_deref())
}

/// Назначает или сразу начинает перезагрузку или выключение сервера.
#[tauri::command]
pub(crate) fn change_power(
    state: State<'_, AppState>,
    server_id: String,
    request: PowerRequest,
    operation_id: Option<String>,
) -> Result<PowerOutcome, AppError> {
    power::change(&state.store, &server_id, &request, operation_id.as_deref())
}

/// Отменяет назначенное, если на сервере всё ещё назначено `plan`.
#[tauri::command]
pub(crate) fn cancel_power(
    state: State<'_, AppState>,
    server_id: String,
    plan: PowerPlan,
    operation_id: Option<String>,
) -> Result<PowerState, AppError> {
    power::cancel(&state.store, &server_id, &plan, operation_id.as_deref())
}

/// Подключается к серверу отдельным соединением и читает признак загрузки.
#[tauri::command]
pub(crate) fn probe_boot(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<BootSign, AppError> {
    power::probe(&state.store, &server_id, operation_id.as_deref())
}
