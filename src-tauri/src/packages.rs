//! Раздел «Пакеты»: пакеты APT в Debian и Ubuntu.

use crate::models::*;
use crate::paging::{page, page_limit};
use crate::ssh::{detect_capabilities, quote_shell, with_client, with_long_work_client};
use crate::storage::Store;
use crate::sudo::execute_privileged_long;

/// Страница пакетов: установленные или найденные по имени. Только APT.
pub fn packages(
    store: &Store,
    server_id: &str,
    query: &str,
    upgrades_only: bool,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<PackagePage, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let capabilities = detect_capabilities(client)?;
        let manager = capabilities.package_manager.unwrap_or_default();
        if manager != "apt-get" {
            return Err(
                "Package management currently supports Debian and Ubuntu APT servers".to_string(),
            );
        }
        let upgrade_output = client
            .exec("LC_ALL=C apt list --upgradable 2>/dev/null || true")?
            .stdout;
        let mut upgrades = std::collections::HashMap::new();
        for line in upgrade_output.lines().skip(1) {
            let Some((name_arch, rest)) = line.split_once('/') else {
                continue;
            };
            let version = rest.split_whitespace().nth(1).unwrap_or_default();
            if !name_arch.is_empty() && !version.is_empty() {
                upgrades.insert(name_arch.to_string(), version.to_string());
            }
        }
        let raw = if query.trim().is_empty() {
            client.exec_ok("dpkg-query -W -f='${binary:Package}\\t${Version}\\t${Architecture}\\t${binary:Summary}\\n' 2>/dev/null || true")?
        } else {
            client.exec_ok(&format!(
                "apt-cache search --names-only {} 2>/dev/null || true",
                quote_shell(query.trim())
            ))?
        };
        let installed_names = if query.trim().is_empty() {
            std::collections::HashSet::new()
        } else {
            client
                .exec("dpkg-query -W -f='${binary:Package}\\n' 2>/dev/null || true")?
                .stdout
                .lines()
                .map(str::to_string)
                .collect()
        };
        let mut items = Vec::new();
        for line in raw.lines() {
            let (name, version, architecture, description, installed) = if query.trim().is_empty() {
                let fields = line.splitn(4, '\t').collect::<Vec<_>>();
                if fields.len() < 4 {
                    continue;
                }
                (fields[0], fields[1], fields[2], fields[3], true)
            } else {
                let Some((name, description)) = line.split_once(" - ") else {
                    continue;
                };
                (name, "", "", description, installed_names.contains(name))
            };
            let upgrade_version = upgrades.get(name).cloned().or_else(|| {
                upgrades.iter().find_map(|(qualified_name, version)| {
                    qualified_name
                        .split_once(':')
                        .and_then(|(base_name, _)| (base_name == name).then(|| version.clone()))
                })
            });
            if upgrades_only && upgrade_version.is_none() {
                continue;
            }
            items.push(PackageInfo {
                name: name.to_string(),
                version: version.to_string(),
                architecture: architecture.to_string(),
                description: description.to_string(),
                installed,
                upgrade_version,
            });
        }
        let limit = page_limit(limit);
        let slice = items
            .into_iter()
            .skip(offset)
            .take(limit + 1)
            .collect::<Vec<_>>();
        Ok(PackagePage {
            manager: "APT".to_string(),
            packages: page(slice, limit),
            pending_upgrades: upgrades.len(),
        })
    })
}

/// Описание пакета из `apt-cache show`, не длиннее ста строк.
pub fn package_details(
    store: &Store,
    server_id: &str,
    name: &str,
    operation_id: Option<&str>,
) -> Result<String, String> {
    validate_package_name(name)?;
    with_client(store, server_id, operation_id, |client, _| {
        client.exec_ok(&format!(
            "apt-cache show {} 2>/dev/null | sed -n '1,100p'",
            quote_shell(name)
        ))
    })
}

/// Обновляет список пакетов, ставит, удаляет или обновляет пакет от root.
/// Возвращает вывод `apt-get`.
pub fn package_action(
    store: &Store,
    server_id: &str,
    action: &str,
    name: Option<&str>,
    operation_id: Option<&str>,
) -> Result<String, String> {
    let command = match action {
        "update" => "DEBIAN_FRONTEND=noninteractive apt-get update".to_string(),
        "upgrade-all" => "DEBIAN_FRONTEND=noninteractive apt-get -y upgrade".to_string(),
        "install" | "remove" | "upgrade" => {
            let name = name.ok_or_else(|| "Choose a package".to_string())?;
            validate_package_name(name)?;
            let verb = if action == "upgrade" {
                "install --only-upgrade"
            } else {
                action
            };
            format!(
                "DEBIAN_FRONTEND=noninteractive apt-get -y {verb} {}",
                quote_shell(name)
            )
        }
        _ => return Err("Unsupported package action".to_string()),
    };
    // Отдельное соединение: пока идёт apt-get, экраны сервера не ждут.
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        // apt-get update/upgrade может молчать по нескольку минут.
        execute_privileged_long(client, profile, store, &command)
    })
}

/// Проверяет имя пакета Debian; допускается архитектура через двоеточие.
fn validate_package_name(value: &str) -> Result<(), String> {
    if value.is_empty()
        || !value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.' | ':'))
    {
        return Err("Invalid package name".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Имя пакета Debian, в том числе с архитектурой.
    #[test]
    fn package_names_are_checked() {
        for name in ["curl", "libstdc++6", "python3.11", "libc6:arm64"] {
            assert!(validate_package_name(name).is_ok(), "{name}");
        }
        for name in ["", "a b", "a;b", "a/b", "a$b", "пакет"] {
            assert!(validate_package_name(name).is_err(), "{name}");
        }
    }
}

/// Сквозные тесты на Debian с настоящим APT; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::ssh::live_tests::systemd_server;

    /// Пакет виден установленным с доступным обновлением, обновляется, удаляется
    /// и ставится снова.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_package_is_found_upgraded_removed_and_installed() {
        let (live, id, _turn) = systemd_server();
        let name = "servmgrbox-demo";
        let act = |action: &str| package_action(&live.store, &id, action, Some(name), None);
        let list = |query: &str, upgrades: bool| {
            packages(&live.store, &id, query, upgrades, 0, 5000, None).unwrap()
        };
        let demo = |page: PackagePage| {
            let mut items = page.packages.items.into_iter();
            items.find(|item| item.name == name)
        };
        // Исходное состояние: прошлый запуск мог прерваться где угодно.
        crate::tier3::run_command(
            &live.store,
            &id,
            "apt-get install -y --allow-downgrades servmgrbox-demo=1.0",
            None,
        )
        .unwrap();
        act("update").unwrap();

        let found = demo(list("", false)).unwrap();
        assert_eq!((found.version.as_str(), found.installed), ("1.0", true));
        assert_eq!(found.upgrade_version.as_deref(), Some("2.0"));
        assert_eq!(found.architecture, "all");
        assert_eq!(found.description, "Test package - with a dash");
        let upgrades = list("", true);
        assert_eq!(
            (upgrades.packages.items.len(), upgrades.pending_upgrades),
            (1, 1)
        );
        let page = packages(&live.store, &id, "", false, 0, 2, None)
            .unwrap()
            .packages;
        assert_eq!((page.items.len(), page.has_more), (2, true));

        act("upgrade").unwrap();
        assert_eq!(demo(list("", false)).unwrap().version, "2.0");
        assert_eq!(list("", true).pending_upgrades, 0);
        act("remove").unwrap();
        assert!(demo(list("", false)).is_none());
        let found = demo(list("servmgrbox", false)).unwrap();
        assert!(!found.installed);
        assert_eq!(found.description, "Test package - with a dash");
        act("install").unwrap();
        assert!(demo(list("servmgrbox", false)).unwrap().installed);
        let details = package_details(&live.store, &id, name, None).unwrap();
        assert!(details.contains("Maintainer: Test"));
        assert!(
            package_action(&live.store, &id, "install", Some("no-such-package"), None).is_err()
        );
    }
}
