//! Хранилище паролей.

use crate::app_state::AppState;
use crate::credentials::CredentialStatus;
use crate::AppError;
use tauri::State;
use zeroize::Zeroizing;

/// Есть ли хранилище паролей и открыто ли оно.
#[tauri::command]
pub(crate) fn get_credential_status(state: State<'_, AppState>) -> CredentialStatus {
    state.store.credentials().status()
}

/// Открывает хранилище паролей или назначает мастер-пароль будущему.
#[tauri::command]
pub(crate) fn unlock_credentials(
    state: State<'_, AppState>,
    master_password: String,
) -> Result<CredentialStatus, AppError> {
    let master_password = Zeroizing::new(master_password);
    state.store.unlock_credentials(master_password.as_str())
}

/// Запирает хранилище паролей; открытые соединения работают дальше.
#[tauri::command]
pub(crate) fn lock_credentials(state: State<'_, AppState>) -> CredentialStatus {
    state.store.credentials().lock()
}

/// Приложением пользуются: срок, после которого хранилище паролей запрётся
/// само, начинается заново.
#[tauri::command]
pub(crate) fn note_use(state: State<'_, AppState>) {
    state.store.credentials().note_use();
}

/// Меняет мастер-пароль; соединений не касается.
#[tauri::command]
pub(crate) fn change_master_password(
    state: State<'_, AppState>,
    current_password: String,
    new_password: String,
) -> Result<CredentialStatus, AppError> {
    let current_password = Zeroizing::new(current_password);
    let new_password = Zeroizing::new(new_password);
    state
        .store
        .credentials()
        .change_master_password(current_password.as_str(), new_password.as_str())
}

/// Удаляет все сохранённые секреты. Подтверждение спрашивает интерфейс.
#[tauri::command]
pub(crate) fn reset_credentials(state: State<'_, AppState>) -> Result<CredentialStatus, AppError> {
    state.store.credentials().reset()
}
