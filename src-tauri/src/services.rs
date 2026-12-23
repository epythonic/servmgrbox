//! Раздел «Службы»: службы systemd.

use crate::models::*;
use crate::paging::{page, page_limit};
use crate::ssh::{quote_shell, validate_unit_name, with_client};
use crate::storage::Store;
use crate::sudo::execute_privileged;

/// Скрипт, который отбирает службы и делит их на страницы.
const SERVICE_LIST_SCRIPT: &str = include_str!("scripts/service_list.sh");
/// Предел его вывода.
const SERVICE_LIST_LIMIT_BYTES: usize = 4 * 1024 * 1024;

/// Страница служб systemd с признаком автозапуска, упавшие первыми. Без systemd
/// список пуст.
pub fn services(
    store: &Store,
    server_id: &str,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<Page<ServiceInfo>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let limit = page_limit(limit);
        let output = client.exec_posix_script_bounded(
            SERVICE_LIST_SCRIPT,
            &[&offset.to_string(), &limit.to_string()],
            SERVICE_LIST_LIMIT_BYTES,
        )?;
        let mut services = parse_services(&output);
        let visible_count = services.len().min(limit);
        if visible_count > 0 {
            let names = services[..visible_count]
                .iter()
                .map(|service| quote_shell(&service.name))
                .collect::<Vec<_>>()
                .join(" ");
            let states = client
                .exec(&format!(
                    "for unit in {names}; do state=\"$(LC_ALL=C systemctl is-enabled \"$unit\" 2>/dev/null || true)\"; printf '%s\\t%s\\n' \"$unit\" \"$state\"; done"
                ))?
                .stdout
                .lines()
                .filter_map(|line| {
                    let (name, state) = line.split_once('\t')?;
                    (!state.is_empty()).then(|| (name.to_string(), state.to_string()))
                })
                .collect::<std::collections::HashMap<_, _>>();
            for service in services.iter_mut().take(visible_count) {
                service.enabled = states.get(&service.name).map(|state| state == "enabled");
            }
        }
        Ok(page(services, limit))
    })
}

/// Читает строки `systemctl list-units` без знаков состояния.
fn parse_services(output: &str) -> Vec<ServiceInfo> {
    output
        .lines()
        .filter_map(|line| {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            let [name, load_state, active_state, sub_state, description @ ..] = fields.as_slice()
            else {
                return None;
            };
            Some(ServiceInfo {
                name: name.to_string(),
                load_state: load_state.to_string(),
                active_state: active_state.to_string(),
                sub_state: sub_state.to_string(),
                description: description.join(" "),
                enabled: None,
            })
        })
        .collect()
}

/// Свойства службы, последние 60 строк её журнала и путь к файлу.
pub fn service_details(
    store: &Store,
    server_id: &str,
    service: &str,
    operation_id: Option<&str>,
) -> Result<ServiceDetails, String> {
    validate_unit_name(service)?;
    with_client(store, server_id, operation_id, |client, _| {
        let properties = client
            .exec(&format!(
                "systemctl show {} --no-pager 2>/dev/null || true",
                quote_shell(service)
            ))?
            .stdout
            .lines()
            .filter_map(|line| {
                line.split_once('=')
                    .map(|(key, value)| (key.to_string(), value.to_string()))
            })
            .filter(|(key, value)| {
                !value.is_empty()
                    && [
                        "Description",
                        "ActiveState",
                        "SubState",
                        "UnitFileState",
                        "FragmentPath",
                        "MainPID",
                        "ExecStart",
                        "MemoryCurrent",
                        "TasksCurrent",
                    ]
                    .contains(&key.as_str())
            })
            .collect();
        let journal = client
            .exec(&format!(
                "journalctl -u {} -n 60 --no-pager -o short-iso 2>/dev/null || true",
                quote_shell(service)
            ))?
            .stdout;
        let unit_file = client
            .exec(&format!(
                "systemctl show {} -p FragmentPath --value --no-pager 2>/dev/null || true",
                quote_shell(service)
            ))?
            .stdout
            .trim()
            .to_string();
        Ok(ServiceDetails {
            name: service.to_string(),
            properties,
            journal,
            unit_file: (!unit_file.is_empty()).then_some(unit_file),
        })
    })
}

/// Запускает, останавливает, перезапускает службу или меняет её автозапуск от
/// root.
pub fn service_action(
    store: &Store,
    server_id: &str,
    service: &str,
    action: &str,
    operation_id: Option<&str>,
) -> Result<(), String> {
    validate_unit_name(service)?;
    if !["start", "stop", "restart", "reload", "enable", "disable"].contains(&action) {
        return Err("Unsupported service action".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        execute_privileged(
            client,
            profile,
            store,
            &format!("systemctl {action} {}", quote_shell(service)),
        )
        .map(|_| ())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Строки systemd 252; описание может быть пустым и содержать пробелы.
    #[test]
    fn units_are_read_from_their_lines() {
        let services = parse_services(
            "aaa-broken.service                   loaded    failed   failed  aaa-broken.service\nssh.service loaded active running OpenBSD Secure Shell server\nempty.service loaded inactive dead\n\n",
        );
        let summary = services
            .iter()
            .map(|service| {
                (
                    service.name.as_str(),
                    service.active_state.as_str(),
                    service.sub_state.as_str(),
                    service.description.as_str(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            summary,
            [
                (
                    "aaa-broken.service",
                    "failed",
                    "failed",
                    "aaa-broken.service"
                ),
                (
                    "ssh.service",
                    "active",
                    "running",
                    "OpenBSD Secure Shell server"
                ),
                ("empty.service", "inactive", "dead", ""),
            ]
        );
        assert!(services
            .iter()
            .all(|service| service.load_state == "loaded"));
    }
}

/// Сквозные тесты на настоящем systemd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::ssh::live_tests::systemd_server;

    /// Упавшая служба стоит первой, отсутствующей нет, а страницы вместе дают
    /// каждую службу один раз.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_failed_services_come_first_and_nothing_is_lost() {
        let (live, id, _turn) = systemd_server();
        let list = |offset, limit| services(&live.store, &id, offset, limit, None).unwrap();
        let all = list(0, 5000);
        assert!(!all.has_more);
        let names = |page: &Page<ServiceInfo>| {
            let names = page.items.iter().map(|service| service.name.clone());
            names.collect::<Vec<_>>()
        };
        assert_eq!(all.items[0].name, "zz-failed.service");
        assert_eq!(all.items[0].active_state, "failed");
        assert_eq!(all.items[0].enabled, Some(true));
        assert!(all
            .items
            .iter()
            .any(|service| service.name == "zz-running.service"
                && service.active_state == "active"
                && service.description == "Test service that runs"));
        assert!(!names(&all).contains(&"zz-missing.service".to_string()));
        assert!(all
            .items
            .iter()
            .all(|service| service.load_state != "not-found"));
        let mut pages = Vec::new();
        loop {
            let page = list(pages.len(), 7);
            pages.extend(names(&page));
            if !page.has_more {
                break;
            }
            assert_eq!(page.items.len(), 7);
        }
        assert_eq!(pages, names(&all));
    }

    /// Сведения о службе и действия с ней: остановка, запуск, автозапуск.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_service_is_described_and_controlled() {
        let (live, id, _turn) = systemd_server();
        let unit = "zz-running.service";
        let act = |action: &str| service_action(&live.store, &id, unit, action, None);
        let details = || service_details(&live.store, &id, unit, None).unwrap();
        let property = |name: &str| {
            details()
                .properties
                .into_iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value)
        };
        act("restart").unwrap();
        act("enable").unwrap();
        assert_eq!(
            details().unit_file.as_deref(),
            Some("/etc/systemd/system/zz-running.service")
        );
        assert!(details().journal.contains("Started zz-running.service"));
        assert_eq!(property("ActiveState").as_deref(), Some("active"));
        assert_eq!(
            property("Description").as_deref(),
            Some("Test service that runs")
        );
        act("reload").unwrap();
        act("stop").unwrap();
        assert_eq!(property("ActiveState").as_deref(), Some("inactive"));
        act("disable").unwrap();
        assert_eq!(property("UnitFileState").as_deref(), Some("disabled"));
        act("enable").unwrap();
        act("start").unwrap();
        assert_eq!(property("ActiveState").as_deref(), Some("active"));
        assert!(act("mask").is_err());
        let error = service_action(&live.store, &id, "zz-failed.service", "start", None);
        assert!(error.unwrap_err().contains("zz-failed.service"));
    }
}
