//! Раздел «Службы»: службы systemd.

use crate::models::*;
use crate::paging::{page, page_limit};
use crate::ssh::{quote_shell, validate_unit_name, with_client};
use crate::storage::Store;
use crate::sudo::execute_privileged;

/// Страница служб systemd с признаком автозапуска. Без systemd список пуст.
pub fn services(
    store: &Store,
    server_id: &str,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<Page<ServiceInfo>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let limit = page_limit(limit);
        let start = offset.saturating_add(1);
        let end = offset.saturating_add(limit).saturating_add(1);
        let output = client.exec_ok(&format!(
            "systemctl list-units --type=service --all --no-legend --no-pager 2>/dev/null | sed -n '{start},{end}p' || true",
        ))?;
        let mut services = Vec::new();
        for line in output.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 4 || !fields[0].ends_with(".service") {
                continue;
            }
            services.push(ServiceInfo {
                name: fields[0].to_string(),
                load_state: fields[1].to_string(),
                active_state: fields[2].to_string(),
                sub_state: fields[3].to_string(),
                description: fields[4..].join(" "),
                enabled: None,
            });
        }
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
