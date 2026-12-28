//! Пользователи и группы.

use crate::accounts::{AccountList, AccountLogins, AccountOutcome, AccountRemovalPlan, NewAccount};
use crate::app_state::AppState;
use crate::{accounts, AppError};
use tauri::State;
use zeroize::Zeroizing;

/// Пользователи и группы сервера.
#[tauri::command]
pub(crate) fn read_accounts(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<AccountList, AppError> {
    accounts::list(&state.store, &server_id, operation_id.as_deref())
}

/// Может ли каждый пользователь войти; без root — «неизвестно» с причиной.
#[tauri::command]
pub(crate) fn read_account_logins(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<AccountLogins, AppError> {
    accounts::logins(&state.store, &server_id, operation_id.as_deref())
}

/// Проверяет поля нового пользователя; к серверу не обращается.
#[tauri::command]
pub(crate) fn check_new_account(input: NewAccount) -> Result<(), AppError> {
    accounts::check_new(&input)
}

/// Создаёт пользователя; без пароля — со входом только по ключу.
#[tauri::command]
pub(crate) fn create_account(
    state: State<'_, AppState>,
    server_id: String,
    input: NewAccount,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    accounts::create(&state.store, &server_id, &input, operation_id.as_deref())
}

/// Описывает, что удалится вместе с пользователем; ничего не меняет.
#[tauri::command]
pub(crate) fn plan_account_removal(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    operation_id: Option<String>,
) -> Result<AccountRemovalPlan, AppError> {
    accounts::removal_plan(&state.store, &server_id, &name, operation_id.as_deref())
}

/// Удаляет пользователя, если UID и каталог прежние; каталог стирает только с
/// `erase_home`.
#[tauri::command]
pub(crate) fn remove_account(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    uid: u32,
    home: String,
    erase_home: bool,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    accounts::remove(
        &state.store,
        &server_id,
        &name,
        uid,
        &home,
        erase_home,
        operation_id.as_deref(),
    )
}

/// Закрывает пользователю вход или возвращает его.
#[tauri::command]
pub(crate) fn set_account_lock(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    uid: u32,
    locked: bool,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    accounts::set_lock(
        &state.store,
        &server_id,
        &name,
        uid,
        locked,
        operation_id.as_deref(),
    )
}

/// Меняет пароль; пользователю соединения — только с `accept_own_password`.
#[tauri::command]
pub(crate) fn set_account_password(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    uid: u32,
    password: String,
    accept_own_password: bool,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    let password = Zeroizing::new(password);
    accounts::set_password(
        &state.store,
        &server_id,
        &name,
        uid,
        &password,
        accept_own_password,
        operation_id.as_deref(),
    )
}

/// Меняет оболочку, если сейчас она `expected`.
#[tauri::command]
pub(crate) fn set_account_shell(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    uid: u32,
    expected: String,
    shell: String,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    accounts::set_shell(
        &state.store,
        &server_id,
        &name,
        uid,
        &expected,
        &shell,
        operation_id.as_deref(),
    )
}

/// Заменяет дополнительные группы, если сейчас их ровно `expected`.
#[tauri::command]
pub(crate) fn change_account_groups(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    expected: Vec<String>,
    groups: Vec<String>,
    accept_admin_loss: bool,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    accounts::set_groups(
        &state.store,
        &server_id,
        &name,
        &expected,
        &groups,
        accept_admin_loss,
        operation_id.as_deref(),
    )
}

/// Создаёт обычную группу.
#[tauri::command]
pub(crate) fn create_account_group(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    accounts::create_group(&state.store, &server_id, &name, operation_id.as_deref())
}

/// Удаляет группу, если её GID прежний.
#[tauri::command]
pub(crate) fn delete_account_group(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    gid: u32,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    accounts::delete_group(
        &state.store,
        &server_id,
        &name,
        gid,
        operation_id.as_deref(),
    )
}
