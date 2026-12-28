//! Службы systemd.

use crate::server_call::ServerCall;
use crate::services::{ServiceAction, ServiceProfile};
use crate::unit_list::ServiceList;
use crate::{services, AppError};

/// Все службы systemd сервера с состоянием автозапуска, упавшие первыми.
/// `keep` — экземпляры шаблонов, которые показать, даже если systemd их выгрузил.
#[tauri::command]
pub(crate) fn list_services(call: ServerCall, keep: Vec<String>) -> Result<ServiceList, AppError> {
    services::list_services(&call, &keep)
}

/// Сведения об одной службе и последние строки её журнала. `whole_journal` — при
/// нужде прочитать журнал от root.
#[tauri::command]
pub(crate) fn read_service(
    call: ServerCall,
    service: String,
    whole_journal: bool,
) -> Result<ServiceProfile, AppError> {
    services::read_service(&call, &service, whole_journal)
}

/// Действие со службой от root. Возвращает её состояние после действия;
/// остановить или выключить службу, через которую подключено приложение,
/// можно только с `access_loss_accepted`.
#[tauri::command]
pub(crate) fn run_service_action(
    call: ServerCall,
    service: String,
    action: ServiceAction,
    access_loss_accepted: bool,
) -> Result<ServiceProfile, AppError> {
    services::run_service_action(&call, &service, action, access_loss_accepted)
}
