//! Учётные записи и группы Linux: список, состояние входа, создание, удаление
//! и изменение.
//!
//! Ошибка здесь стирает чужие данные, открывает закрытый вход или лишает
//! администратора доступа, поэтому каждое изменение — скрипт из
//! `scripts/account_*.sh`: он сверяет запись с тем, что видел пользователь, и
//! отказывает словом причины. Что получилось, приложение узнаёт, прочитав
//! состояние заново, а не по коду программы (`docs/AUDIT.md`, пункт 1.8).
//!
//! Свою учётную запись после изменения проверяет новое соединение (`own.rs`).
//!
//! Изменения идут от root по второму соединению и после начала не отменяются.

mod change;
mod create;
#[cfg(test)]
mod live_tests;
mod login;
mod own;
mod read;
mod remove;
mod server;

use crate::account_failure::{AccountFailure, AccountReason};
use crate::models::{AccountList, AccountLogins, AccountOutcome, AccountRemovalPlan, NewAccount};
use crate::ssh::{with_client, with_long_work_client};
use crate::storage::Store;
use crate::AppError;
use server::Server;
use std::time::Duration;

/// Сколько ждать ответа скрипта. Стирание большого каталога идёт молча.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(900);
/// Длиннее этого имя не примет `useradd`.
const LONGEST_NAME: usize = 32;

/// Проверяет имя новой записи или группы. Программы сервера принимают и
/// другие, но имя из цифр путают с номером, а необычные знаки ломают чужие
/// скрипты.
fn check_new_name(name: &str) -> Result<(), AppError> {
    let first = |ch: char| ch.is_ascii_alphabetic() || ch == '_';
    if name.len() <= LONGEST_NAME
        && name.starts_with(first)
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Ok(());
    }
    Err(AccountFailure::about(AccountReason::BadName, name, "").into())
}

/// Проверяет имя, которое на сервере уже есть: сервер его принял, поэтому
/// отклоняется лишь то, что программа приняла бы за параметр, список или
/// другую строку базы.
fn check_known_name(name: &str) -> Result<(), AppError> {
    if name.is_empty()
        || name.starts_with('-')
        || name.contains([':', ','])
        || name.chars().any(char::is_control)
    {
        return Err(AccountFailure::about(AccountReason::BadName, name, "").into());
    }
    Ok(())
}

/// Читает пользователей и группы сервера. Root не нужен.
pub fn list(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<AccountList, AppError> {
    with_client(store, server_id, operation_id, |client, _| {
        read::read(client)
    })
}

/// Читает состояние входа. Без root ответ — «неизвестно» с причиной.
pub fn logins(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<AccountLogins, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        login::read(&mut Server {
            client,
            profile,
            store,
        })
    })
}

/// Проверяет поля новой записи; к серверу не обращается.
pub fn check_new(input: &NewAccount) -> Result<(), AppError> {
    create::check(input)
}

/// План удаления записи для вопроса. Нужен root, ничего не меняет.
pub fn removal_plan(
    store: &Store,
    server_id: &str,
    name: &str,
    operation_id: Option<&str>,
) -> Result<AccountRemovalPlan, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        remove::plan(
            &mut Server {
                client,
                profile,
                store,
            },
            name,
        )
    })
}

/// Выполняет изменение на втором соединении сервера: оно бывает долгим, а
/// экраны не должны его ждать.
fn on_server(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
    change: impl FnOnce(&mut Server) -> Result<AccountOutcome, AppError>,
) -> Result<AccountOutcome, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        change(&mut Server {
            client,
            profile,
            store,
        })
    })
}

/// Создаёт пользователя; без пароля в `input` он входит только по ключу.
pub fn create(
    store: &Store,
    server_id: &str,
    input: &NewAccount,
    operation_id: Option<&str>,
) -> Result<AccountOutcome, AppError> {
    on_server(store, server_id, operation_id, |server| {
        create::create(server, input)
    })
}

/// Удаляет запись, если UID и каталог на сервере те же, что в плане. Каталог
/// стирается только с `erase_home`.
pub fn remove(
    store: &Store,
    server_id: &str,
    name: &str,
    uid: u32,
    home: &str,
    erase_home: bool,
    operation_id: Option<&str>,
) -> Result<AccountOutcome, AppError> {
    on_server(store, server_id, operation_id, |server| {
        remove::remove(server, name, uid, home, erase_home)
    })
}

/// Закрывает вход записи (`lock`) или возвращает его.
pub fn set_lock(
    store: &Store,
    server_id: &str,
    name: &str,
    uid: u32,
    lock: bool,
    operation_id: Option<&str>,
) -> Result<AccountOutcome, AppError> {
    on_server(store, server_id, operation_id, |server| {
        change::set_lock(server, name, uid, lock)
    })
}

/// Меняет пароль. Пользователю соединения — только с `accept_own`.
pub fn set_password(
    store: &Store,
    server_id: &str,
    name: &str,
    uid: u32,
    password: &str,
    accept_own: bool,
    operation_id: Option<&str>,
) -> Result<AccountOutcome, AppError> {
    on_server(store, server_id, operation_id, |server| {
        change::set_password(server, name, uid, password, accept_own)
    })
}

/// Меняет оболочку, если сейчас она `expected`.
pub fn set_shell(
    store: &Store,
    server_id: &str,
    name: &str,
    uid: u32,
    expected: &str,
    shell: &str,
    operation_id: Option<&str>,
) -> Result<AccountOutcome, AppError> {
    on_server(store, server_id, operation_id, |server| {
        change::set_shell(server, name, uid, expected, shell)
    })
}

/// Заменяет дополнительные группы, если сейчас их ровно `expected`. Потеря
/// root у пользователя соединения — только с `accept_loss`.
pub fn set_groups(
    store: &Store,
    server_id: &str,
    name: &str,
    expected: &[String],
    groups: &[String],
    accept_loss: bool,
    operation_id: Option<&str>,
) -> Result<AccountOutcome, AppError> {
    on_server(store, server_id, operation_id, |server| {
        change::set_groups(server, name, expected, groups, accept_loss)
    })
}

/// Создаёт группу.
pub fn create_group(
    store: &Store,
    server_id: &str,
    name: &str,
    operation_id: Option<&str>,
) -> Result<AccountOutcome, AppError> {
    on_server(store, server_id, operation_id, |server| {
        change::create_group(server, name)
    })
}

/// Удаляет группу, если её GID прежний.
pub fn delete_group(
    store: &Store,
    server_id: &str,
    name: &str,
    gid: u32,
    operation_id: Option<&str>,
) -> Result<AccountOutcome, AppError> {
    on_server(store, server_id, operation_id, |server| {
        change::delete_group(server, name, gid)
    })
}

/// Общие данные модульных тестов.
#[cfg(test)]
mod testing {
    use super::server::ActiveUser;
    use crate::account_failure::{AccountFailure, AccountReason};
    use crate::app_error::Refusal;
    use crate::AppError;

    /// Список строк из литералов.
    pub(super) fn list(values: &[&str]) -> Vec<String> {
        values.iter().map(ToString::to_string).collect()
    }

    /// Пользователь соединения без прав root.
    pub(super) fn alice() -> ActiveUser {
        ActiveUser {
            name: "alice".to_string(),
            uid: 1000,
            groups: list(&["alice", "docker"]),
        }
    }

    /// Причина отказа; тест падает, если отказа нет.
    pub(super) fn reason_of<T: std::fmt::Debug>(result: Result<T, AppError>) -> AccountReason {
        AccountFailure::of(&result.unwrap_err()).unwrap().reason
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Новое имя строже имени, которое на сервере уже есть.
    #[test]
    fn a_new_name_is_stricter_than_a_known_one() {
        let long = "a".repeat(33);
        for name in ["", "-r", "a b", "a;b", "1a", "x$", "Ёж", long.as_str()] {
            assert!(check_new_name(name).is_err(), "{name:?}");
        }
        for name in ["www-data", "_apt", "ivan.petrov", "Bob"] {
            assert!(check_new_name(name).is_ok(), "{name:?}");
        }
        for name in ["", "-r", "a,b", "a:b", "a\nb"] {
            assert!(check_known_name(name).is_err(), "{name:?}");
        }
        for name in ["machines$", "domain users", "1a", long.as_str()] {
            assert!(check_known_name(name).is_ok(), "{name:?}");
        }
    }
}
