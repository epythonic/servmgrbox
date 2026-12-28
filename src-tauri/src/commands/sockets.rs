//! Открытые порты и соединения.

use crate::server_call::ServerCall;
use crate::socket_items::SocketList;
use crate::sockets::SocketOwners;
use crate::{sockets, AppError};

/// Открытые порты и соединения сервера. Root не нужен.
#[tauri::command]
pub(crate) fn read_sockets(call: ServerCall) -> Result<SocketList, AppError> {
    sockets::list(&call)
}

/// Программы открытых портов, прочитанные от root; без него — «неизвестно» с
/// причиной.
#[tauri::command]
pub(crate) fn read_socket_owners(call: ServerCall) -> Result<SocketOwners, AppError> {
    sockets::owners(&call)
}
