//! SSH-ключи, с которыми входят на сервер.

use crate::authorized_keys::{
    KeyAddResult, KeyList, KeyPreview, KeyRemoveResult, KeyRisk, KeySettings, SshdSettings,
};
use crate::server_call::ServerCall;
use crate::{authorized_keys, AppError};

/// Ключи подключённого пользователя и то, как их поймёт sshd. `settings` —
/// настройки, прочитанные `read_key_settings`; без них о части ключей сказать
/// нечего.
#[tauri::command]
pub(crate) fn list_authorized_keys(
    call: ServerCall,
    settings: Option<SshdSettings>,
) -> Result<KeyList, AppError> {
    authorized_keys::list(&call, settings.as_ref())
}

/// Настройки sshd для подключённого пользователя. Нужен root; без него ответ —
/// «неизвестны» с причиной, а не ошибка.
#[tauri::command]
pub(crate) fn read_key_settings(call: ServerCall) -> Result<KeySettings, AppError> {
    authorized_keys::settings(&call)
}

/// Разбирает ключ, который пользователь ещё вводит. К серверу не обращается.
#[tauri::command]
pub(crate) fn inspect_public_key(text: String) -> Result<KeyPreview, AppError> {
    authorized_keys::inspect(&text)
}

/// Добавляет ключ в файл подключённого пользователя.
#[tauri::command]
pub(crate) fn add_authorized_key(call: ServerCall, key: String) -> Result<KeyAddResult, AppError> {
    authorized_keys::add(&call, &key)
}

/// Удаляет ключ по идентификатору строки из списка. `accepted` — опасности, с
/// которыми пользователь согласился; если их больше, ничего не пишется.
#[tauri::command]
pub(crate) fn remove_authorized_key(
    call: ServerCall,
    id: String,
    accepted: Vec<KeyRisk>,
    settings: Option<SshdSettings>,
) -> Result<KeyRemoveResult, AppError> {
    authorized_keys::remove(&call, &id, &accepted, settings.as_ref())
}
