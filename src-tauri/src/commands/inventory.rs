//! Прошлые сводки и опись серверов, обход.

use crate::app_state::AppState;
use crate::inventory::{InventoryPart, InventoryRecord, VisitOutcome, VisitPlan, VisitRecord};
use crate::models::SummaryAddress;
use crate::server_summaries::{SavedSummary, ServerSummary};
use crate::{inventory, server_summaries, AppError};
use tauri::State;

/// Последнее известное о состоянии серверов: для списка серверов.
#[tauri::command]
pub(crate) fn get_server_summaries(
    state: State<'_, AppState>,
) -> Result<Vec<SavedSummary>, AppError> {
    server_summaries::list(&state.store)
}

/// Запоминает сводку сервера, если он всё ещё на том адресе, где её получили.
#[tauri::command]
pub(crate) fn save_server_summary(
    state: State<'_, AppState>,
    server_id: String,
    address: SummaryAddress,
    summary: ServerSummary,
) -> Result<(), AppError> {
    server_summaries::save(&state.store, &server_id, &address, &summary)
}

/// Опись всех серверов, какой её прочитали в последний раз. К серверам не
/// обращается.
#[tauri::command]
pub(crate) fn get_inventory(state: State<'_, AppState>) -> Result<Vec<InventoryRecord>, AppError> {
    inventory::records::list(&state.store)
}

/// Последние неудачные визиты обхода: они видны рядом с описью и после перезапуска.
#[tauri::command]
pub(crate) fn get_server_visits(state: State<'_, AppState>) -> Result<Vec<VisitRecord>, AppError> {
    inventory::visits::list(&state.store)
}

/// Что известно об обходе заранее. С `secrets` просит отпереть хранилище, если оно
/// кому-то из серверов нужно; сама ни к кому не подключается.
#[tauri::command]
pub(crate) fn plan_visits(
    state: State<'_, AppState>,
    secrets: bool,
) -> Result<Vec<VisitPlan>, AppError> {
    inventory::visit::plan(&state.store, secrets)
}

/// Один визит обхода: подключиться, прочитать опись и отключиться. Вопросов не
/// задаёт: то, что решает пользователь, возвращается итогом. `open` — в плане сервер
/// был подключён, и входить на него заново нельзя.
#[tauri::command]
pub(crate) fn visit_server(
    state: State<'_, AppState>,
    server_id: String,
    open: bool,
    operation_id: Option<String>,
) -> Result<VisitOutcome, AppError> {
    inventory::visit::visit(&state.store, &server_id, open, operation_id.as_deref())
}

/// Читает и запоминает часть описи подключённого сервера. `as_root` ставит только
/// просьба пользователя. `None` — сервер тем временем сменил адрес или удалён.
#[tauri::command]
pub(crate) fn read_inventory_part(
    state: State<'_, AppState>,
    server_id: String,
    part: InventoryPart,
    as_root: bool,
    operation_id: Option<String>,
) -> Result<Option<InventoryRecord>, AppError> {
    inventory::read_part(
        &state.store,
        &server_id,
        part,
        as_root,
        operation_id.as_deref(),
    )
}
