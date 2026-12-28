//! Службы systemd.

use crate::app_state::AppState;
use crate::services::{ServiceAction, ServiceProfile};
use crate::unit_list::ServiceList;
use crate::{services, AppError};
use tauri::State;

/// Все службы systemd сервера с состоянием автозапуска, упавшие первыми.
/// `keep` — экземпляры шаблонов, которые показать, даже если systemd их выгрузил.
#[tauri::command]
pub(crate) fn list_services(
    state: State<'_, AppState>,
    server_id: String,
    keep: Vec<String>,
    operation_id: Option<String>,
) -> Result<ServiceList, AppError> {
    services::list_services(&state.store, &server_id, &keep, operation_id.as_deref())
}

/// Сведения об одной службе и последние строки её журнала. `whole_journal` — при
/// нужде прочитать журнал от root.
#[tauri::command]
pub(crate) fn read_service(
    state: State<'_, AppState>,
    server_id: String,
    service: String,
    whole_journal: bool,
    operation_id: Option<String>,
) -> Result<ServiceProfile, AppError> {
    services::read_service(
        &state.store,
        &server_id,
        &service,
        whole_journal,
        operation_id.as_deref(),
    )
}

/// Действие со службой от root. Возвращает её состояние после действия;
/// остановить или выключить службу, через которую подключено приложение,
/// можно только с `access_loss_accepted`.
#[tauri::command]
pub(crate) fn run_service_action(
    state: State<'_, AppState>,
    server_id: String,
    service: String,
    action: ServiceAction,
    access_loss_accepted: bool,
    operation_id: Option<String>,
) -> Result<ServiceProfile, AppError> {
    services::run_service_action(
        &state.store,
        &server_id,
        &service,
        action,
        access_loss_accepted,
        operation_id.as_deref(),
    )
}
