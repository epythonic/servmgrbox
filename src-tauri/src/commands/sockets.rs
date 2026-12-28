//! Открытые порты и соединения.

use crate::app_state::AppState;
use crate::socket_items::SocketList;
use crate::sockets::SocketOwners;
use crate::{sockets, AppError};
use tauri::State;

/// Открытые порты и соединения сервера. Root не нужен.
#[tauri::command]
pub(crate) fn read_sockets(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<SocketList, AppError> {
    sockets::list(&state.store, &server_id, operation_id.as_deref())
}

/// Программы открытых портов, прочитанные от root; без него — «неизвестно» с
/// причиной.
#[tauri::command]
pub(crate) fn read_socket_owners(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<SocketOwners, AppError> {
    sockets::owners(&state.store, &server_id, operation_id.as_deref())
}
