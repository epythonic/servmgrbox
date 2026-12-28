//! Сохранённые серверы, их форма и файл со списком.

use crate::app_state::AppState;
use crate::credentials::SavedSecrets;
use crate::local_path::expand_home;
use crate::models::{ServerDraft, ServerProfile};
use crate::private_keys::KeyFileCheck;
use crate::server_list_file::ServerListPreview;
use crate::servers::{ServerDeleteResult, ServerSaveResult};
use crate::ssh_agent::AgentKeys;
use crate::ssh_config::SshSources;
use crate::{private_keys, server_list_file, servers, ssh_agent, ssh_config, AppError};
use std::path::PathBuf;
use tauri::State;
use zeroize::Zeroizing;

/// Сохранённые серверы: избранные впереди, дальше по имени.
#[tauri::command]
pub(crate) fn list_servers(state: State<'_, AppState>) -> Result<Vec<ServerProfile>, AppError> {
    state.store.list_servers()
}

/// Ключи и записи `~/.ssh/config` для формы сервера. Только читает.
#[tauri::command]
pub(crate) fn read_ssh_sources() -> SshSources {
    let ssh_dir = expand_home("~/.ssh");
    SshSources {
        keys: private_keys::list(&ssh_dir),
        entries: ssh_config::read(&ssh_dir),
    }
}

/// Что за файл указан закрытым ключом; содержимое в ответ не попадает.
#[tauri::command]
pub(crate) fn inspect_private_key(path: String) -> KeyFileCheck {
    private_keys::inspect(&expand_home(&path))
}

/// Ключи агента по этому адресу, а без него — системного агента. К серверам не
/// обращается; ждёт ответа не дольше десяти секунд. `known` — ключ, уже
/// выбранный в форме.
#[tauri::command]
pub(crate) fn list_agent_keys(path: Option<String>, known: Option<String>) -> AgentKeys {
    let path = path.as_deref().map(str::trim);
    ssh_agent::list(path.filter(|path| !path.is_empty()), known.as_deref())
}

/// Какие секреты сервера сохранены; `None`, если хранилище заперто.
#[tauri::command]
pub(crate) fn get_saved_secrets(
    state: State<'_, AppState>,
    server_id: String,
) -> Option<SavedSecrets> {
    state.store.credentials().saved(&server_id)
}

/// У каких серверов сохранение этого черновика закроет соединения. Ничего не
/// меняет.
#[tauri::command]
pub(crate) fn get_server_change_effect(
    state: State<'_, AppState>,
    draft: ServerDraft,
) -> Result<Vec<String>, AppError> {
    servers::save_effect(&state.store, &draft)
}

/// У каких серверов соединения закроет удаление этого. Ничего не меняет.
#[tauri::command]
pub(crate) fn get_server_delete_effect(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<String>, AppError> {
    servers::delete_effect(&state.store, &server_id)
}

/// Сохраняет сервер вместе с секретами и закрывает соединения, которые относились
/// к прежним настройкам.
#[tauri::command]
pub(crate) fn save_server(
    state: State<'_, AppState>,
    draft: ServerDraft,
) -> Result<ServerSaveResult, AppError> {
    let saved = servers::save(&state.store, &draft)?;
    state.close_servers(&saved.invalidated_server_ids);
    Ok(saved)
}

/// Удаляет сервер, а затем закрывает его соединения и соединения тех, кто ходил
/// через него.
#[tauri::command]
pub(crate) fn delete_server(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<ServerDeleteResult, AppError> {
    let deleted = servers::delete(&state.store, &server_id)?;
    state.close_servers(&deleted.invalidated_server_ids);
    Ok(deleted)
}

/// Выгружает список серверов в зашифрованный файл; отвечает, сколько их в нём.
#[tauri::command]
pub(crate) fn export_server_list(
    state: State<'_, AppState>,
    path: PathBuf,
    password: String,
) -> Result<usize, AppError> {
    let password = Zeroizing::new(password);
    server_list_file::export(&state.store, &path, &password)
}

/// Отказывает, если это не файл со списком серверов: пароль тогда не спрашивают.
#[tauri::command]
pub(crate) fn check_server_list(path: PathBuf) -> Result<(), AppError> {
    server_list_file::check_file(&path)
}

/// Показывает, что в файле со списком серверов. Ничего не меняет.
#[tauri::command]
pub(crate) fn preview_server_list(
    state: State<'_, AppState>,
    path: PathBuf,
    password: String,
) -> Result<ServerListPreview, AppError> {
    let password = Zeroizing::new(password);
    server_list_file::preview(&state.store, &path, &password)
}

/// Добавляет новые серверы из показанного файла; отвечает, сколько их.
#[tauri::command]
pub(crate) fn import_server_list(
    state: State<'_, AppState>,
    path: PathBuf,
    password: String,
    fingerprint: String,
) -> Result<usize, AppError> {
    let password = Zeroizing::new(password);
    server_list_file::import(&state.store, &path, &password, &fingerprint)
}
