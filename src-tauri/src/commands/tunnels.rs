//! Туннели.

use crate::app_state::AppState;
use crate::tunnels::{TunnelConfig, TunnelInput, TunnelReport};
use crate::{tunnels, AppError};
use tauri::State;

/// Сохранённые туннели сервера.
#[tauri::command]
pub(crate) fn get_tunnels(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<TunnelConfig>, AppError> {
    tunnels::list(&state.store, &server_id)
}

/// Состояния туннелей сервера. Дальше о переменах сообщает событие
/// `tunnel-changed`.
#[tauri::command]
pub(crate) fn get_tunnel_states(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<TunnelReport>, AppError> {
    Ok(tunnels::states(&tunnels::list(&state.store, &server_id)?))
}

/// Проверяет и сохраняет туннель. Работающий продолжает работать с прежними
/// настройками, пока его не запустят снова.
#[tauri::command]
pub(crate) fn save_tunnel(
    state: State<'_, AppState>,
    input: TunnelInput,
) -> Result<TunnelConfig, AppError> {
    tunnels::save(&state.store, &input)
}

/// Останавливает туннель и удаляет его.
#[tauri::command]
pub(crate) fn delete_tunnel(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    tunnels::delete(&state.store, &id)
}

/// Запускает туннель; работающий запускается заново. Отвечает, когда им можно
/// пользоваться или стало ясно, что нельзя.
#[tauri::command]
pub(crate) fn start_tunnel(
    state: State<'_, AppState>,
    id: String,
    operation_id: Option<String>,
) -> Result<TunnelReport, AppError> {
    tunnels::start_saved(&state.store, &id, operation_id.as_deref())
}

/// Останавливает туннель; отвечает, когда порт свободен.
#[tauri::command]
pub(crate) fn stop_tunnel(id: String) -> Result<(), AppError> {
    tunnels::stop(&id)
}
