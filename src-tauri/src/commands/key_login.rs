//! Переход сервера с пароля на SSH-ключ.

use crate::app_state::AppState;
use crate::authorized_keys::SshdSettings;
use crate::credentials::Secret;
use crate::key_login::{LoginKeyChoice, LoginKeyFile};
use crate::local_path::expand_home;
use crate::server_call::ServerCall;
use crate::servers::ServerSaveResult;
use crate::{key_login, AppError};
use tauri::State;

/// Папка ключей этого компьютера.
const KEY_FOLDER: &str = "~/.ssh";

/// Ключи этого компьютера, на которые можно перевести сервер, и причина, если
/// нельзя. К серверу не обращается.
#[tauri::command]
pub(crate) fn list_login_keys(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<LoginKeyFile>, AppError> {
    key_login::list(&state.store, &server_id, &expand_home(KEY_FOLDER))
}

/// Создаёт ключ на этом компьютере. `phrase` нет, только если пользователь от неё
/// отказался.
#[tauri::command]
pub(crate) fn create_login_key(phrase: Option<Secret>) -> Result<LoginKeyFile, AppError> {
    key_login::create(&expand_home(KEY_FOLDER), phrase.as_ref())
}

/// Переводит сервер на этот ключ и закрывает соединения, открытые по паролю.
/// Ошибка — вход остался прежним.
#[tauri::command]
pub(crate) fn switch_to_key(
    state: State<'_, AppState>,
    call: ServerCall,
    key: LoginKeyChoice,
    settings: Option<SshdSettings>,
) -> Result<ServerSaveResult, AppError> {
    let saved = key_login::switch(&call, &key, settings.as_ref())?;
    state.close_servers(&saved.invalidated_server_ids);
    Ok(saved)
}
