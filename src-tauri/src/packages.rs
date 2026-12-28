//! Раздел «Пакеты»: состояние, поиск, план и изменение пакетов через APT и apk.
//!
//! Пользователь соглашается не на имя, а на план сервера: что поставится,
//! обновится и удалится. Перед изменением план строится заново, и если он
//! другой, ничего не меняется. План, который удаляет SSH-сервер, оболочку
//! входа, sudo или сам менеджер пакетов, отклоняется.
//!
//! Менеджеры различаются только словами: они лежат в `apt.rs` и `apk.rs`, а
//! команды — в `scripts/package_*.sh`.

mod apk;
mod apt;
mod change;
#[cfg(test)]
mod live_tests;
mod plan;
mod read;

use crate::models::{
    ListsRefresh, PackageChange, PackageDetails, PackageOutcome, PackagePlan, PackageSearch,
    PackageState,
};
use crate::package_failure::{PackageFailure, PackageReason};
use crate::ssh::{with_client, with_long_work_client};
use crate::storage::Store;
use crate::AppError;
use change::Server;

/// Проверяет имя пакета. Оно начинается с буквы или цифры, поэтому параметром
/// не станет; архитектура допускается через двоеточие. Знаки «+» и «-» на конце
/// APT понял бы как действие, если такого пакета нет: это видно в плане.
fn check_name(name: &str) -> Result<(), AppError> {
    let (package, architecture) = name.split_once(':').unwrap_or((name, "all"));
    let fits = package.starts_with(|first: char| first.is_ascii_alphanumeric())
        && package
            .chars()
            .all(|sign| sign.is_ascii_alphanumeric() || matches!(sign, '+' | '-' | '.' | '_'))
        && !architecture.is_empty()
        && architecture
            .chars()
            .all(|sign| sign.is_ascii_alphanumeric() || sign == '-');
    if fits {
        return Ok(());
    }
    Err(PackageFailure::named(PackageReason::BadName, name).into())
}

/// Слово изменения для скриптов и имя пакета, если изменение об одном пакете.
fn change_words(change: &PackageChange) -> (&'static str, Option<&str>) {
    match change {
        PackageChange::Install { name } => ("install", Some(name)),
        PackageChange::Remove { name } => ("remove", Some(name)),
        PackageChange::Upgrade { name } => ("upgrade", Some(name)),
        PackageChange::UpgradeAll => ("upgrade-all", None),
        PackageChange::UpgradeSecurity => ("upgrade-security", None),
        PackageChange::Finish => ("finish", None),
    }
}

/// Читает установленные пакеты, обновления и занятость менеджера. Root не
/// нужен.
pub fn state(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<PackageState, AppError> {
    with_client(store, server_id, operation_id, |client, _| {
        read::state(client)
    })
}

/// Ищет в репозиториях пакеты, в имени которых есть текст запроса.
pub fn search(
    store: &Store,
    server_id: &str,
    query: &str,
    operation_id: Option<&str>,
) -> Result<PackageSearch, AppError> {
    with_client(store, server_id, operation_id, |client, _| {
        read::search(client, query)
    })
}

/// Читает сведения о пакете: установленном или из репозитория.
pub fn details(
    store: &Store,
    server_id: &str,
    name: &str,
    operation_id: Option<&str>,
) -> Result<PackageDetails, AppError> {
    with_client(store, server_id, operation_id, |client, _| {
        read::details(client, name)
    })
}

/// Строит план изменения для вопроса. Ничего не меняет, root не нужен.
pub fn plan(
    store: &Store,
    server_id: &str,
    change: &PackageChange,
    operation_id: Option<&str>,
) -> Result<PackagePlan, AppError> {
    with_client(store, server_id, operation_id, |client, _| {
        plan::build(client, change)
    })
}

/// Выполняет изменение по второму соединению, если план сервера всё ещё
/// состоит из строк `shown`.
pub fn change(
    store: &Store,
    server_id: &str,
    change: &PackageChange,
    shown: &[String],
    operation_id: Option<&str>,
) -> Result<PackageOutcome, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let mut server = Server {
            client,
            profile,
            store,
        };
        change::run(&mut server, change, shown)
    })
}

/// Узнаёт исход изменения, которого приложение не дождалось, по его плану.
pub fn check(
    store: &Store,
    server_id: &str,
    change: &PackageChange,
    plan: &PackagePlan,
    operation_id: Option<&str>,
) -> Result<PackageOutcome, AppError> {
    with_client(store, server_id, operation_id, |client, _| {
        change::check(client, change, plan)
    })
}

/// Обновляет на сервере списки репозиториев. Нужен root.
pub fn refresh(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ListsRefresh, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        change::refresh(&mut Server {
            client,
            profile,
            store,
        })
    })
}

/// Общие данные модульных тестов.
#[cfg(test)]
mod testing {
    use crate::models::{
        Package, PackageManager, PackageState, PackageUpgrade, PackageWork, RebootNeed,
    };

    /// Установленный пакет.
    pub(super) fn package(name: &str, version: &str, upgrade: Option<&str>, held: bool) -> Package {
        Package {
            name: name.to_string(),
            version: version.to_string(),
            architecture: "all".to_string(),
            description: String::new(),
            held,
            upgrade: upgrade.map(|version| PackageUpgrade {
                version: version.to_string(),
                security: None,
            }),
        }
    }

    /// Спокойный сервер с этими пакетами.
    pub(super) fn state_with(manager: PackageManager, packages: Vec<Package>) -> PackageState {
        PackageState {
            manager,
            packages,
            upgrades_known: true,
            detail: String::new(),
            lists_updated_at: Some(1),
            work: PackageWork::Idle,
            unfinished: Vec::new(),
            interrupted: false,
            reboot: RebootNeed::Unknown {
                running: String::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Имя не становится параметром, шаблоном или меткой репозитория.
    #[test]
    fn package_names_are_checked() {
        for name in [
            "curl",
            "libstdc++6",
            "g++",
            "python3.11",
            "libc6:arm64",
            "7zip",
            "gst_all",
        ] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        for name in [
            "",
            "-y",
            "a b",
            "a;b",
            "a/b",
            "a$b",
            "пакет",
            "!curl",
            "a=1",
            "a@edge",
            "a*",
            "a:",
            ":a",
            ".a",
        ] {
            assert!(check_name(name).is_err(), "{name}");
        }
    }
}
