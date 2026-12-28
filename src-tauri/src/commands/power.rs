//! Перезагрузка и выключение.

use crate::power::{AccessForecast, BootSign, PowerOutcome, PowerPlan, PowerRequest, PowerState};
use crate::server_call::ServerCall;
use crate::{power, AppError};

/// Что назначено на сервере, что ему помешает и нужна ли перезагрузка.
#[tauri::command]
pub(crate) fn get_power_state(call: ServerCall) -> Result<PowerState, AppError> {
    power::state(&call)
}

/// Вернётся ли доступ к серверу после перезагрузки. Ничего не меняет, нужен root.
#[tauri::command]
pub(crate) fn check_access_after_reboot(call: ServerCall) -> Result<AccessForecast, AppError> {
    power::forecast(&call)
}

/// Назначает или сразу начинает перезагрузку или выключение сервера.
#[tauri::command]
pub(crate) fn change_power(
    call: ServerCall,
    request: PowerRequest,
) -> Result<PowerOutcome, AppError> {
    power::change(&call, &request)
}

/// Отменяет назначенное, если на сервере всё ещё назначено `plan`.
#[tauri::command]
pub(crate) fn cancel_power(call: ServerCall, plan: PowerPlan) -> Result<PowerState, AppError> {
    power::cancel(&call, &plan)
}

/// Подключается к серверу отдельным соединением и читает признак загрузки.
#[tauri::command]
pub(crate) fn probe_boot(call: ServerCall) -> Result<BootSign, AppError> {
    power::probe(&call)
}
