//! SSH-ключи, с которыми входят на сервер.

use crate::app_state::AppState;
use crate::authorized_keys::{
    KeyAddResult, KeyList, KeyPreview, KeyRemoveResult, KeyRisk, KeySettings, SshdSettings,
};
use crate::{authorized_keys, AppError};
use tauri::State;

/// Ключи подключённого пользователя и то, как их поймёт sshd. `settings` —
/// настройки, прочитанные `read_key_settings`; без них о части ключей сказать
/// нечего.
#[tauri::command]
pub(crate) fn list_authorized_keys(
    state: State<'_, AppState>,
    server_id: String,
    settings: Option<SshdSettings>,
    operation_id: Option<String>,
) -> Result<KeyList, AppError> {
    authorized_keys::list(
        &state.store,
        &server_id,
        settings.as_ref(),
        operation_id.as_deref(),
    )
}

/// Настройки sshd для подключённого пользователя. Нужен root; без него ответ —
/// «неизвестны» с причиной, а не ошибка.
#[tauri::command]
pub(crate) fn read_key_settings(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<KeySettings, AppError> {
    authorized_keys::settings(&state.store, &server_id, operation_id.as_deref())
}

/// Разбирает ключ, который пользователь ещё вводит. К серверу не обращается.
#[tauri::command]
pub(crate) fn inspect_public_key(text: String) -> Result<KeyPreview, AppError> {
    authorized_keys::inspect(&text)
}

/// Добавляет ключ в файл подключённого пользователя.
#[tauri::command]
pub(crate) fn add_authorized_key(
    state: State<'_, AppState>,
    server_id: String,
    key: String,
    operation_id: Option<String>,
) -> Result<KeyAddResult, AppError> {
    authorized_keys::add(&state.store, &server_id, &key, operation_id.as_deref())
}

/// Удаляет ключ по идентификатору строки из списка. `accepted` — опасности, с
/// которыми пользователь согласился; если их больше, ничего не пишется.
#[tauri::command]
pub(crate) fn remove_authorized_key(
    state: State<'_, AppState>,
    server_id: String,
    id: String,
    accepted: Vec<KeyRisk>,
    settings: Option<SshdSettings>,
    operation_id: Option<String>,
) -> Result<KeyRemoveResult, AppError> {
    authorized_keys::remove(
        &state.store,
        &server_id,
        &id,
        &accepted,
        settings.as_ref(),
        operation_id.as_deref(),
    )
}
