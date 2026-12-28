//! Пользователи и группы.

use crate::accounts::{AccountList, AccountLogins, AccountOutcome, AccountRemovalPlan, NewAccount};
use crate::server_call::ServerCall;
use crate::{accounts, AppError};
use zeroize::Zeroizing;

/// Пользователи и группы сервера.
#[tauri::command]
pub(crate) fn read_accounts(call: ServerCall) -> Result<AccountList, AppError> {
    accounts::list(&call)
}

/// Может ли каждый пользователь войти; без root — «неизвестно» с причиной.
#[tauri::command]
pub(crate) fn read_account_logins(call: ServerCall) -> Result<AccountLogins, AppError> {
    accounts::logins(&call)
}

/// Проверяет поля нового пользователя; к серверу не обращается.
#[tauri::command]
pub(crate) fn check_new_account(input: NewAccount) -> Result<(), AppError> {
    accounts::check_new(&input)
}

/// Создаёт пользователя; без пароля — со входом только по ключу.
#[tauri::command]
pub(crate) fn create_account(
    call: ServerCall,
    input: NewAccount,
) -> Result<AccountOutcome, AppError> {
    accounts::create(&call, &input)
}

/// Описывает, что удалится вместе с пользователем; ничего не меняет.
#[tauri::command]
pub(crate) fn plan_account_removal(
    call: ServerCall,
    name: String,
) -> Result<AccountRemovalPlan, AppError> {
    accounts::removal_plan(&call, &name)
}

/// Удаляет пользователя, если UID и каталог прежние; каталог стирает только с
/// `erase_home`.
#[tauri::command]
pub(crate) fn remove_account(
    call: ServerCall,
    name: String,
    uid: u32,
    home: String,
    erase_home: bool,
) -> Result<AccountOutcome, AppError> {
    accounts::remove(&call, &name, uid, &home, erase_home)
}

/// Закрывает пользователю вход или возвращает его.
#[tauri::command]
pub(crate) fn set_account_lock(
    call: ServerCall,
    name: String,
    uid: u32,
    locked: bool,
) -> Result<AccountOutcome, AppError> {
    accounts::set_lock(&call, &name, uid, locked)
}

/// Меняет пароль; пользователю соединения — только с `accept_own_password`.
#[tauri::command]
pub(crate) fn set_account_password(
    call: ServerCall,
    name: String,
    uid: u32,
    password: String,
    accept_own_password: bool,
) -> Result<AccountOutcome, AppError> {
    let password = Zeroizing::new(password);
    accounts::set_password(&call, &name, uid, &password, accept_own_password)
}

/// Меняет оболочку, если сейчас она `expected`.
#[tauri::command]
pub(crate) fn set_account_shell(
    call: ServerCall,
    name: String,
    uid: u32,
    expected: String,
    shell: String,
) -> Result<AccountOutcome, AppError> {
    accounts::set_shell(&call, &name, uid, &expected, &shell)
}

/// Заменяет дополнительные группы, если сейчас их ровно `expected`.
#[tauri::command]
pub(crate) fn change_account_groups(
    call: ServerCall,
    name: String,
    expected: Vec<String>,
    groups: Vec<String>,
    accept_admin_loss: bool,
) -> Result<AccountOutcome, AppError> {
    accounts::set_groups(&call, &name, &expected, &groups, accept_admin_loss)
}

/// Создаёт обычную группу.
#[tauri::command]
pub(crate) fn create_account_group(
    call: ServerCall,
    name: String,
) -> Result<AccountOutcome, AppError> {
    accounts::create_group(&call, &name)
}

/// Удаляет группу, если её GID прежний.
#[tauri::command]
pub(crate) fn delete_account_group(
    call: ServerCall,
    name: String,
    gid: u32,
) -> Result<AccountOutcome, AppError> {
    accounts::delete_group(&call, &name, gid)
}
