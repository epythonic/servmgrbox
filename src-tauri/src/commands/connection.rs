//! Соединение с сервером: вход, ключ сервера, отмена операций.

use crate::app_state::AppState;
use crate::overview::ServerConnection;
use crate::{inventory, overview, ssh, AppError};
use tauri::State;

/// Подключается к серверу и отвечает, что на нём есть. Удачный вход снимает с сервера
/// отметку о неудачном: обход снова может его посещать.
#[tauri::command]
pub(crate) fn connect_server(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ServerConnection, AppError> {
    let connection = overview::connect(&state.store, &server_id, operation_id.as_deref())?;
    inventory::visits::connected(&state.store, &server_id)?;
    Ok(connection)
}

/// Заменяет записанный ключ сервера тем, который видел пользователь.
#[tauri::command]
pub(crate) fn replace_host_key(
    state: State<'_, AppState>,
    server_id: String,
    expected_host: String,
    expected_port: u16,
    expected_fingerprint: String,
) -> Result<(), AppError> {
    ssh::replace_host_key(
        &state.store,
        &server_id,
        &expected_host,
        expected_port,
        &expected_fingerprint,
    )
}

/// Записывает ключ нового сервера, с которым согласился пользователь.
#[tauri::command]
pub(crate) fn accept_host_key(
    state: State<'_, AppState>,
    server_id: String,
    expected_host: String,
    expected_port: u16,
    expected_fingerprint: String,
) -> Result<(), AppError> {
    ssh::accept_host_key(
        &state.store,
        &server_id,
        &expected_host,
        expected_port,
        &expected_fingerprint,
    )
}

/// Отменяет операцию интерфейса, в том числе ещё не начатую.
#[tauri::command]
pub(crate) fn cancel_operation(operation_id: String) -> Result<(), AppError> {
    ssh::cancel_operation(&operation_id);
    Ok(())
}

/// Закрывает соединения сервера вместе с его терминалами, журналами и туннелями.
/// Описания туннелей остаются, их можно запустить снова.
#[tauri::command]
pub(crate) fn disconnect_server(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<(), AppError> {
    state.close_servers(&[server_id]);
    Ok(())
}
