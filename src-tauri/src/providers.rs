use crate::container_runtime;
use crate::models::*;
use crate::remote_write::{is_directory, remote_path};
use crate::ssh::{
    bounded_output, command_error, detect_capabilities, ensure_not_cancelled, is_permission_error,
    parse_capabilities_probe, posix_script_command, quote_shell, with_client, ContainerRuntime,
    COMMAND_TIMEOUT, LONG_COMMAND_TIMEOUT, MAX_LOG_OUTPUT_BYTES,
};
use crate::storage::Store;
use crate::sudo::{execute_privileged, execute_privileged_bounded, execute_privileged_long};
use chrono::Utc;
use serde_json::Value;
use ssh2::{ErrorCode, FileStat, RenameFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};

const MAX_PAGE_SIZE: usize = 5_000;
const MAX_OVERVIEW_OUTPUT_BYTES: usize = 256 * 1024;
const MAX_DOCKER_PAGE_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
const OVERVIEW_SECTION_MARKER: &str = "__SERVMGRBOX_OVERVIEW_V1__";
const DOCKER_ITEMS_MARKER: &str = "__SERVMGRBOX_DOCKER_ITEMS_V1__";
const DOCKER_STATS_MARKER: &str = "__SERVMGRBOX_DOCKER_STATS_V1__";
const OVERVIEW_SCRIPT: &str = r#"
marker() { printf '\n__SERVMGRBOX_OVERVIEW_V1__%s\n' "$1"; }

cpu_before=$(awk '/^cpu / {print $2,$3,$4,$5,$6,$7,$8,$9; exit}' /proc/stat 2>/dev/null)

marker profile
hostname_value=$(hostname 2>/dev/null || uname -n 2>/dev/null)
kernel_value=$(uname -r 2>/dev/null)
printf 'hostname\t%s\n' "${hostname_value:-unknown}"
printf 'kernel\t%s\n' "${kernel_value:-unknown}"

marker capabilities
printf 'distro\t'
os_release=
if [ -r /etc/os-release ]; then os_release=/etc/os-release
elif [ -r /usr/lib/os-release ]; then os_release=/usr/lib/os-release
fi
if [ -n "$os_release" ]; then
  . "$os_release"
  printf '%s' "${PRETTY_NAME:-${NAME:-Linux}}"
else
  uname -s 2>/dev/null || printf Linux
fi
printf '\narchitecture\t'
uname -m 2>/dev/null || printf unknown
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  printf 'command\tsystemctl\n'
fi
for name in docker podman sudo ss netstat journalctl crontab; do
  if command -v "$name" >/dev/null 2>&1; then printf 'command\t%s\n' "$name"; fi
done
printf 'root\t'
if [ "$(id -u 2>/dev/null)" = 0 ]; then printf true; else printf false; fi
printf '\nlogread\t'
if command -v logread >/dev/null 2>&1 && logread -l 1 >/dev/null 2>&1; then printf true; else printf false; fi
printf '\ncoreutils\t'
case "$(ls --version 2>/dev/null | sed -n '1p')" in
  *'GNU coreutils'*) printf GNU ;;
  *) if command -v busybox >/dev/null 2>&1; then printf BusyBox; else printf POSIX/other; fi ;;
esac
printf '\npackageManager\t'
for name in apt-get dnf yum zypper pacman apk; do
  if command -v "$name" >/dev/null 2>&1; then printf '%s' "$name"; break; fi
done
printf '\n'

marker memory
cat /proc/meminfo 2>/dev/null || true

marker storage
df -Pk 2>/dev/null || df -kP 2>/dev/null || true

marker uptime
awk '{print int($1); exit}' /proc/uptime 2>/dev/null || printf '0\n'
cat /proc/loadavg 2>/dev/null || printf '0 0 0\n'

marker network
network_value=
if command -v ip >/dev/null 2>&1; then
  network_value=$(ip -o addr show scope global 2>/dev/null || true)
fi
if [ -z "$network_value" ]; then network_value=$(hostname -I 2>/dev/null || true); fi
printf '%s\n' "$network_value"

if ! sleep 0.25 2>/dev/null; then sleep 1 2>/dev/null || true; fi
marker cpu
printf 'before\t%s\n' "$cpu_before"
printf 'after\t'
awk '/^cpu / {print $2,$3,$4,$5,$6,$7,$8,$9; exit}' /proc/stat 2>/dev/null
printf '\n'
printf 'cores\t'
(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || awk '/^processor[[:space:]]*:/ {count++} END {print count+0}' /proc/cpuinfo 2>/dev/null || printf 1)
printf 'model\t'
awk -F: '/model name|Hardware|Processor/ {gsub(/^[[:space:]]+/, "", $2); if ($2 != "") {print $2; exit}}' /proc/cpuinfo 2>/dev/null
"#;
const DOCKER_COLLECTION_SCRIPT: &str = r#"
runtime=$1
section=$2
offset=$3
limit=$4
case "$offset:$limit" in *[!0-9:]*|:*) printf 'Invalid page bounds\n' >&2; exit 64 ;; esac
start=$((offset + 1))
end=$((offset + limit + 1))

case "$section" in
  containers)
    "$runtime" ps -a --format '{{json .}}' >/dev/null || exit $?
    items=$("$runtime" ps -a --format '{{json .}}' | sed -n "${start},${end}p")
    ;;
  images)
    "$runtime" image ls --format '{{json .}}' >/dev/null || exit $?
    items=$("$runtime" image ls --format '{{json .}}' | sed -n "${start},${end}p")
    ;;
  volumes)
    "$runtime" volume ls --format '{{json .}}' >/dev/null || exit $?
    items=$("$runtime" volume ls --format '{{json .}}' | sed -n "${start},${end}p")
    ;;
  networks)
    "$runtime" network ls --format '{{json .}}' >/dev/null || exit $?
    items=$("$runtime" network ls --format '{{json .}}' | sed -n "${start},${end}p")
    ;;
  *) printf 'Unknown container resource section\n' >&2; exit 64 ;;
esac

printf '__SERVMGRBOX_DOCKER_ITEMS_V1__\n%s\n' "$items"
printf '__SERVMGRBOX_DOCKER_STATS_V1__\n'
if [ "$section" = containers ] && [ -n "$items" ]; then
  ids=$(printf '%s\n' "$items" | sed -n 's/.*"ID"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | sed -n '/^[[:alnum:]_.:-][[:alnum:]_.:-]*$/p' | sed -n "1,${limit}p")
  if [ -n "$ids" ]; then
    # Identifiers are allowlisted above, so intentional field splitting passes
    # the page as individual runtime arguments without evaluating shell syntax.
    "$runtime" stats --no-stream --format '{{json .}}' $ids 2>/dev/null || true
  fi
fi
"#;

fn page_limit(limit: usize) -> usize {
    limit.clamp(1, MAX_PAGE_SIZE)
}

fn page<T>(mut items: Vec<T>, limit: usize) -> Page<T> {
    let has_more = items.len() > limit;
    items.truncate(limit);
    Page { items, has_more }
}

pub fn connect(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ServerConnection, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        client.check_cancelled()?;
        Ok(ServerConnection {
            server_id: profile.id.clone(),
            connected_at: Utc::now().to_rfc3339(),
        })
    })
}

pub fn dashboard(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<DashboardCard>, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        let output =
            client.exec_posix_script_bounded(OVERVIEW_SCRIPT, &[], MAX_OVERVIEW_OUTPUT_BYTES)?;
        let sections = parse_overview_sections(&output);
        let capabilities = parse_capabilities_probe(section(&sections, "capabilities"));
        client.remember_capabilities(capabilities.clone());
        let profile_values = parse_keyed_section(section(&sections, "profile"));
        let cpu_values = parse_keyed_section(section(&sections, "cpu"));
        let mut uptime_lines = section(&sections, "uptime").lines();
        let uptime_seconds = uptime_lines
            .next()
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0);
        let mut interfaces = parse_interfaces(section(&sections, "network"));
        if interfaces.is_empty() {
            let addresses = section(&sections, "network")
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>();
            if !addresses.is_empty() {
                interfaces.push(NetworkInterface {
                    name: "network".to_string(),
                    addresses,
                });
            }
        }
        let cpu_model = cpu_values.get("model").copied().unwrap_or_default().trim();
        Ok(vec![
            DashboardCard::Profile {
                summary: ConnectionSummary {
                    server_id: profile.id.clone(),
                    hostname: profile_values
                        .get("hostname")
                        .copied()
                        .unwrap_or("unknown")
                        .trim()
                        .to_string(),
                    os: capabilities
                        .distro
                        .clone()
                        .unwrap_or_else(|| "Linux".to_string()),
                    kernel: profile_values
                        .get("kernel")
                        .copied()
                        .unwrap_or("unknown")
                        .trim()
                        .to_string(),
                    architecture: capabilities.architecture.clone(),
                    capabilities,
                    connected_at: Utc::now().to_rfc3339(),
                },
            },
            DashboardCard::Cpu {
                cpu_percent: parse_cpu_utilization(
                    cpu_values.get("before").copied().unwrap_or_default(),
                    cpu_values.get("after").copied().unwrap_or_default(),
                ),
                cpu_cores: cpu_values
                    .get("cores")
                    .and_then(|value| value.trim().parse().ok())
                    .filter(|cores| *cores > 0)
                    .unwrap_or(1),
                cpu_model: if cpu_model.is_empty() {
                    "Unknown CPU".to_string()
                } else {
                    cpu_model.to_string()
                },
            },
            DashboardCard::Memory {
                memory: parse_memory(section(&sections, "memory")),
                swap: parse_swap(section(&sections, "memory")),
            },
            DashboardCard::Storage {
                disks: parse_disks(section(&sections, "storage")),
            },
            DashboardCard::Uptime {
                uptime_seconds,
                load_averages: parse_load_averages(uptime_lines.next().unwrap_or_default()),
            },
            DashboardCard::Network { interfaces },
        ])
    })
}

fn parse_overview_sections(output: &str) -> HashMap<String, String> {
    let mut sections = HashMap::new();
    let mut current: Option<String> = None;
    for line in output.lines() {
        if let Some(name) = line.strip_prefix(OVERVIEW_SECTION_MARKER) {
            current = Some(name.trim().to_string());
            sections
                .entry(name.trim().to_string())
                .or_insert_with(String::new);
        } else if let Some(name) = current.as_ref() {
            let value = sections.entry(name.clone()).or_insert_with(String::new);
            value.push_str(line);
            value.push('\n');
        }
    }
    sections
}

fn section<'a>(sections: &'a HashMap<String, String>, name: &str) -> &'a str {
    sections.get(name).map(String::as_str).unwrap_or_default()
}

fn parse_keyed_section(value: &str) -> HashMap<&str, &str> {
    value
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect()
}

pub fn processes(
    store: &Store,
    server_id: &str,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<Page<ProcessInfo>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let limit = page_limit(limit);
        let start = offset.saturating_add(1);
        let end = offset.saturating_add(limit).saturating_add(1);
        let fallback_start = start.saturating_add(1);
        let fallback_end = end.saturating_add(1);
        let output = client.exec_ok(&format!(
            "if ps -eo pid=,user=,%cpu=,%mem=,rss=,etimes=,args= --sort=-%cpu >/dev/null 2>&1; then printf 'servmgrbox-eo\\n'; ps -eo pid=,user=,%cpu=,%mem=,rss=,etimes=,args= --sort=-%cpu | sed -n '{start},{end}p'; else printf 'servmgrbox-aux\\n'; ps aux | sed -n '1p;{fallback_start},{fallback_end}p'; fi",
        ))?;
        let mut lines = output.lines();
        let layout = lines.next().unwrap_or_default();
        let mut processes = Vec::new();
        if layout == "servmgrbox-aux" {
            let headers = lines
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>();
            let column = |names: &[&str]| {
                headers
                    .iter()
                    .position(|header| names.iter().any(|name| header.eq_ignore_ascii_case(name)))
            };
            let Some(pid_index) = column(&["PID"]) else {
                return Ok(page(processes, limit));
            };
            let Some(user_index) = column(&["USER"]) else {
                return Ok(page(processes, limit));
            };
            let cpu_index = column(&["%CPU", "CPU"]);
            let memory_index = column(&["%MEM", "MEM"]);
            let rss_index = column(&["RSS"]);
            let command_index =
                column(&["COMMAND", "CMD"]).unwrap_or(headers.len().saturating_sub(1));
            for line in lines {
                let fields = line.split_whitespace().collect::<Vec<_>>();
                let Some(pid) = fields.get(pid_index).and_then(|value| value.parse().ok()) else {
                    continue;
                };
                let Some(user) = fields.get(user_index) else {
                    continue;
                };
                processes.push(ProcessInfo {
                    pid,
                    user: (*user).to_string(),
                    cpu_percent: cpu_index
                        .and_then(|index| fields.get(index))
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0.0),
                    memory_percent: memory_index
                        .and_then(|index| fields.get(index))
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0.0),
                    rss_bytes: rss_index
                        .and_then(|index| fields.get(index))
                        .and_then(|value| value.parse::<u64>().ok())
                        .unwrap_or(0)
                        * 1024,
                    runtime_seconds: 0,
                    command: fields.get(command_index..).unwrap_or_default().join(" "),
                });
            }
            return Ok(page(processes, limit));
        }
        for line in lines {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 7 {
                continue;
            }
            let Ok(pid) = fields[0].parse() else { continue };
            let command_index = 6;
            processes.push(ProcessInfo {
                pid,
                user: fields[1].to_string(),
                cpu_percent: fields[2].parse().unwrap_or(0.0),
                memory_percent: fields[3].parse().unwrap_or(0.0),
                rss_bytes: fields[4].parse::<u64>().unwrap_or(0) * 1024,
                runtime_seconds: fields[5].parse().unwrap_or(0),
                command: fields[command_index..].join(" "),
            });
        }
        Ok(page(processes, limit))
    })
}

/// Завершает процесс: сигналом TERM или, с `force`, KILL.
pub fn signal_process(
    store: &Store,
    server_id: &str,
    pid: u32,
    force: bool,
    operation_id: Option<&str>,
) -> Result<(), String> {
    if pid == 0 {
        return Err("Refusing to signal PID 0".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        send_signal(client, profile, store, pid, force)
    })
}

/// Скрипт отправки сигнала; его проверяют и сценарии в `scripts/access/`.
const SIGNAL_SCRIPT: &str = include_str!("scripts/signal_process.sh");
/// Код `SIGNAL_SCRIPT`: процесса уже нет.
const SIGNAL_NO_PROCESS: i32 = 43;
/// Код `SIGNAL_SCRIPT`: процесс чужой, сигнал не отправлен.
const SIGNAL_NEEDS_ROOT: i32 = 44;

/// Отправляет сигнал процессу один раз: от пользователя соединения или, если
/// процесс чужой, от root.
fn send_signal(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    pid: u32,
    force: bool,
) -> Result<(), String> {
    let signal = if force { "KILL" } else { "TERM" };
    let output = client.exec_with_input(
        &posix_script_command("env LC_ALL=C sh -s", &[&pid.to_string(), signal]),
        Some(SIGNAL_SCRIPT.as_bytes()),
    )?;
    match output.exit_code {
        0 => Ok(()),
        SIGNAL_NO_PROCESS => Err(format!("There is no process {pid} on the server anymore")),
        SIGNAL_NEEDS_ROOT => {
            execute_privileged(client, profile, store, &format!("kill -{signal} {pid}")).map(|_| ())
        }
        _ => Err(command_error(&output)),
    }
}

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
    with_client(store, server_id, operation_id, |client, profile| {
        // apt-get update/upgrade может молчать по нескольку минут.
        execute_privileged_long(client, profile, store, &command)
    })
}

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

pub fn docker_snapshot(
    store: &Store,
    server_id: &str,
    section: &str,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<DockerPage, String> {
    if !["containers", "images", "volumes", "networks"].contains(&section) {
        return Err("Unknown Docker section".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = container_runtime::detect(client)?;
        let limit = page_limit(limit);
        let (items_output, stats_output) =
            docker_collection(client, profile, store, &runtime, section, offset, limit)?;
        let mut result = DockerPage {
            runtime: runtime.program.clone(),
            section: section.to_string(),
            containers: Vec::new(),
            images: Vec::new(),
            volumes: Vec::new(),
            networks: Vec::new(),
            has_more: false,
        };
        match section {
            "containers" => {
                let container_page = page(parse_docker_containers(&items_output), limit);
                let stats = parse_docker_stats(&stats_output);
                result.containers = container_page
                    .items
                    .into_iter()
                    .map(|mut container| {
                        if let Some(stat) = stats
                            .iter()
                            .find(|stat| stat.id == container.id || stat.name == container.name)
                        {
                            container.cpu_percent = stat.cpu_percent;
                            container.memory_usage_bytes = stat.memory_usage_bytes;
                            container.memory_limit_bytes = stat.memory_limit_bytes;
                            container.memory_percent = stat.memory_percent;
                            container.network_rx_bytes = stat.network_rx_bytes;
                            container.network_tx_bytes = stat.network_tx_bytes;
                            container.block_read_bytes = stat.block_read_bytes;
                            container.block_write_bytes = stat.block_write_bytes;
                        }
                        container
                    })
                    .collect();
                result.has_more = container_page.has_more;
            }
            "images" => {
                let items = page(parse_docker_images(&items_output), limit);
                result.images = items.items;
                result.has_more = items.has_more;
            }
            "volumes" => {
                let items = page(parse_docker_volumes(&items_output), limit);
                result.volumes = items.items;
                result.has_more = items.has_more;
            }
            "networks" => {
                let items = page(parse_docker_networks(&items_output), limit);
                result.networks = items.items;
                result.has_more = items.has_more;
            }
            _ => unreachable!(),
        }
        Ok(result)
    })
}

pub fn docker_action(
    store: &Store,
    server_id: &str,
    action: &str,
    target: &str,
    operation_id: Option<&str>,
) -> Result<(), String> {
    if ![
        "start",
        "stop",
        "restart",
        "pause",
        "unpause",
        "rm",
        "rmi",
        "volume-rm",
        "network-rm",
        "volume-create",
        "network-create",
    ]
    .contains(&action)
    {
        return Err("Unsupported Docker action".to_string());
    }
    if target.trim().is_empty() {
        return Err("Choose a Docker resource first".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = container_runtime::detect(client)?;
        let program = &runtime.program;
        let command = match action {
            "volume-create" => format!("{program} volume create {}", quote_shell(target)),
            "network-create" => format!("{program} network create {}", quote_shell(target)),
            "volume-rm" => format!("{program} volume rm {}", quote_shell(target)),
            "network-rm" => format!("{program} network rm {}", quote_shell(target)),
            "rmi" => format!("{program} image rm {}", quote_shell(target)),
            "rm" => format!("{program} rm {}", quote_shell(target)),
            _ => format!("{program} {action} {}", quote_shell(target)),
        };
        let output = container_runtime::run(
            client,
            profile,
            store,
            &runtime,
            &command,
            None,
            COMMAND_TIMEOUT,
        )?;
        if output.exit_code == 0 {
            Ok(())
        } else {
            Err(command_error(&output))
        }
    })
}

pub fn container_exec(
    store: &Store,
    server_id: &str,
    container: &str,
    operation_id: Option<&str>,
) -> Result<ContainerExec, String> {
    if container.trim().is_empty() {
        return Err("Choose a container first".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        let (command, shell) =
            container_runtime::terminal_command(client, profile, store, container)?;
        Ok(ContainerExec {
            command,
            shell: shell.to_string(),
        })
    })
}

pub fn docker_inspect(
    store: &Store,
    server_id: &str,
    target: &str,
    kind: &str,
    operation_id: Option<&str>,
) -> Result<String, String> {
    if target.trim().is_empty() {
        return Err("Choose a Docker resource first".to_string());
    }
    let kind = match kind {
        "container" | "image" | "volume" | "network" => kind,
        _ => return Err("Unsupported Docker resource".to_string()),
    };
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = container_runtime::detect(client)?;
        let program = &runtime.program;
        let command = if kind == "container" {
            format!("{program} inspect {}", quote_shell(target))
        } else {
            format!("{program} {kind} inspect {}", quote_shell(target))
        };
        run_container_log_command(client, profile, store, &runtime, &command)
    })
}

pub fn docker_pull(
    store: &Store,
    server_id: &str,
    image: &str,
    operation_id: Option<&str>,
) -> Result<String, String> {
    if image.trim().is_empty() {
        return Err("Enter an image name".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = container_runtime::detect(client)?;
        let command = format!("{} pull {}", runtime.program, quote_shell(image));
        // На медленном канале загрузка образа может молчать минутами.
        let output = container_runtime::run(
            client,
            profile,
            store,
            &runtime,
            &command,
            None,
            LONG_COMMAND_TIMEOUT,
        )?;
        if output.exit_code == 0 {
            Ok(output.stdout)
        } else {
            Err(command_error(&output))
        }
    })
}

pub fn docker_create(
    store: &Store,
    server_id: &str,
    input: &DockerCreateInput,
    operation_id: Option<&str>,
) -> Result<String, String> {
    if input.image.trim().is_empty() {
        return Err("Enter a Docker image".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        create_container(client, profile, store, input)
    })
}

/// Создаёт и запускает контейнер одной командой `run`; она выполняется не
/// больше одного раза.
fn create_container(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    input: &DockerCreateInput,
) -> Result<String, String> {
    let runtime = container_runtime::detect(client)?;
    let mut command = format!("{} run", runtime.program);
    if input.detached {
        command.push_str(" -d");
    }
    if input.remove_on_exit {
        command.push_str(" --rm");
    }
    if let Some(name) = input
        .name
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        command.push_str(&format!(" --name {}", quote_shell(name)));
    }
    if let Some(policy) = input
        .restart_policy
        .as_deref()
        .filter(|value| ["no", "always", "unless-stopped", "on-failure"].contains(value))
    {
        command.push_str(&format!(" --restart {}", quote_shell(policy)));
    }
    if let Some(memory) = input
        .memory_limit
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        command.push_str(&format!(" --memory {}", quote_shell(memory)));
    }
    if let Some(cpu) = input
        .cpu_limit
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        command.push_str(&format!(" --cpus {}", quote_shell(cpu)));
    }
    for port in &input.ports {
        if !port.trim().is_empty() {
            command.push_str(&format!(" -p {}", quote_shell(port)));
        }
    }
    for env in &input.environment {
        if !env.trim().is_empty() {
            command.push_str(&format!(" -e {}", quote_shell(env)));
        }
    }
    for volume in &input.volumes {
        if !volume.trim().is_empty() {
            command.push_str(&format!(" -v {}", quote_shell(volume)));
        }
    }
    for network in &input.networks {
        if !network.trim().is_empty() {
            command.push_str(&format!(" --network {}", quote_shell(network)));
        }
    }
    command.push_str(&format!(" {}", quote_shell(&input.image)));
    if let Some(command_text) = input
        .command
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        command.push_str(&format!(" sh -lc {}", quote_shell(command_text)));
    }
    let output = container_runtime::run(
        client,
        profile,
        store,
        &runtime,
        &command,
        None,
        COMMAND_TIMEOUT,
    )?;
    if output.exit_code == 0 {
        Ok(output.stdout.trim().to_string())
    } else {
        let error = command_error(&output);
        if input
            .command
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
            && output.exit_code == 127
        {
            Err(format!(
                    "The image could not run the requested command through sh (exit status 127). It may be a shell-less/distroless image. Runtime detail: {error}"
                ))
        } else {
            Err(error)
        }
    }
}

pub fn logs(
    store: &Store,
    server_id: &str,
    request: &LogsRequest,
    operation_id: Option<&str>,
) -> Result<String, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        let command = log_command(client, profile, store, request, false)?;
        if reads_container(request) {
            let runtime = container_runtime::detect(client)?;
            run_container_log_command(client, profile, store, &runtime, &command)
        } else {
            run_log_command(client, profile, store, &command)
        }
    })
}

pub(crate) fn log_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &LogsRequest,
    follow: bool,
) -> Result<String, String> {
    let lines = if follow {
        request.lines.min(5000)
    } else {
        request.lines.clamp(1, 5000)
    };
    match resolved_log_source(request) {
        "container" | "docker" => {
            let container =
                required_log_value(request.container.as_deref(), "Choose a container first")?;
            let runtime = container_runtime::detect(client)?;
            let mut command =
                docker_logs_command(&runtime.program, container, lines, request.since.as_deref())?;
            if follow {
                command = command.replacen(" logs ", " logs --follow ", 1);
                if lines == 0 {
                    command = command.replacen("--tail 1", "--tail 0", 1);
                }
            }
            Ok(command)
        }
        "compose" => {
            let path = required_log_value(
                request.compose_path.as_deref(),
                "Choose a Compose project first",
            )?;
            if path.contains(['\n', '\r', '\0']) {
                return Err("Choose a valid Compose file".to_string());
            }
            let mut args = format!("logs --tail {lines}");
            if follow {
                args.push_str(" --follow");
            }
            if let Some(since) = docker_since_shell_argument(request.since.as_deref())? {
                args.push_str(&format!(" --since {since}"));
            }
            if let Some(service) = request
                .service
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                validate_simple_log_name(service, "Compose service")?;
                args.push_str(&format!(" {}", quote_shell(service)));
            }
            Ok(crate::compose::compose_command(path, &args))
        }
        "file" => {
            let path = required_log_value(request.file_path.as_deref(), "Choose a log file first")?;
            validate_log_path(path)?;
            let tail_flag = if follow { "-F" } else { "" };
            let tail = format!("tail -n {lines} {tail_flag} -- {}", quote_shell(path));
            if let Some(container) = request
                .container
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                let runtime = container_runtime::detect(client)?;
                let shell = container_runtime::container_shell(
                    client, profile, store, &runtime, container,
                )?;
                let program = &runtime.program;
                Ok(format!(
                    "{program} exec {} {} -c {}",
                    quote_shell(container),
                    quote_shell(shell),
                    quote_shell(&tail)
                ))
            } else {
                Ok(tail)
            }
        }
        "system" => {
            let capabilities = detect_capabilities(client)?;
            if capabilities.journalctl {
                let mut command = format!("journalctl -n {lines} --no-pager -o short-iso");
                if follow {
                    command.push_str(" --follow");
                }
                if let Some(service) = request
                    .service
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    validate_unit_name(service)?;
                    command.push_str(&format!(" -u {}", quote_shell(service)));
                }
                if let Some(since) = request
                    .since
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    command.push_str(&format!(" --since {}", quote_shell(since)));
                }
                if let Some(query) = request
                    .query
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    command.push_str(&format!(
                        " --grep {}",
                        quote_shell(&journal_grep_pattern(query))
                    ));
                }
                match request.severity.as_deref() {
                    Some("error") => command.push_str(" -p err"),
                    Some("warn") => command.push_str(" -p warning"),
                    Some("all") | None => {}
                    Some(_) => return Err("Unsupported log severity".to_string()),
                }
                Ok(command)
            } else if capabilities.logread {
                if follow {
                    return Err("Live streaming is unavailable for this syslog buffer".to_string());
                }
                Ok(format!("logread -l {lines}"))
            } else {
                Err("No supported system log source is available on this server".to_string())
            }
        }
        _ => Err("Unsupported log source".to_string()),
    }
}

pub(crate) fn log_access_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &LogsRequest,
) -> Result<String, String> {
    match resolved_log_source(request) {
        "system" => Ok("journalctl -n 1 --no-pager >/dev/null".to_string()),
        "container" | "docker" => {
            let container =
                required_log_value(request.container.as_deref(), "Choose a container first")?;
            Ok(format!(
                "{} inspect {} >/dev/null",
                container_runtime::detect(client)?.program,
                quote_shell(container)
            ))
        }
        "compose" => {
            let path = required_log_value(
                request.compose_path.as_deref(),
                "Choose a Compose project first",
            )?;
            Ok(format!(
                "{} >/dev/null",
                crate::compose::compose_command(path, "ps")
            ))
        }
        "file" => {
            let path = required_log_value(request.file_path.as_deref(), "Choose a log file first")?;
            validate_log_path(path)?;
            if let Some(container) = request
                .container
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                let runtime = container_runtime::detect(client)?;
                let shell = container_runtime::container_shell(
                    client, profile, store, &runtime, container,
                )?;
                let program = &runtime.program;
                Ok(format!(
                    "{program} exec {} {} -c {}",
                    quote_shell(container),
                    quote_shell(shell),
                    quote_shell(&format!(
                        "if [ ! -e {path} ] || [ -r {path} ]; then exit 0; else echo 'Permission denied' >&2; exit 1; fi",
                        path = quote_shell(path)
                    ))
                ))
            } else {
                let path = quote_shell(path);
                Ok(format!(
                    "if [ ! -e {path} ] || [ -r {path} ]; then exit 0; else echo 'Permission denied' >&2; exit 1; fi"
                ))
            }
        }
        _ => Err("Unsupported log source".to_string()),
    }
}

/// Берётся ли журнал через Docker или Podman: сам журнал контейнера либо файл
/// внутри него.
fn reads_container(request: &LogsRequest) -> bool {
    match resolved_log_source(request) {
        "container" | "docker" => true,
        "file" => request
            .container
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty()),
        _ => false,
    }
}

fn resolved_log_source(request: &LogsRequest) -> &str {
    if request
        .file_path
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        "file"
    } else if request
        .compose_path
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        "compose"
    } else if request
        .container
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        "container"
    } else {
        request.source.as_str()
    }
}

fn required_log_value<'a>(value: Option<&'a str>, message: &str) -> Result<&'a str, String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| message.to_string())
}

fn validate_log_path(path: &str) -> Result<(), String> {
    if !path.starts_with('/') || path.contains(['\n', '\r', '\0']) {
        return Err("Enter an absolute log file path".to_string());
    }
    Ok(())
}

fn validate_simple_log_name(value: &str, label: &str) -> Result<(), String> {
    if value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.'))
    {
        Ok(())
    } else {
        Err(format!("Invalid {label}"))
    }
}

pub fn ports(
    store: &Store,
    server_id: &str,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<Page<PortInfo>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let capabilities = detect_capabilities(client)?;
        let limit = page_limit(limit);
        let end = offset.saturating_add(limit).saturating_add(1);
        let (output, parser) = match capabilities.network_tool.as_deref() {
            Some("ss") => {
                let start = offset.saturating_add(1);
                (
                    client
                        .exec(&format!(
                            "ss -H -tunap 2>/dev/null | sed -n '{start},{end}p'"
                        ))?
                        .stdout,
                    parse_ss_ports as fn(&str) -> Vec<PortInfo>,
                )
            }
            Some("netstat") => {
                let start = offset.saturating_add(3);
                let end = end.saturating_add(2);
                (
                    client
                        .exec(&format!(
                            "netstat -tunap 2>/dev/null | sed -n '{start},{end}p'"
                        ))?
                        .stdout,
                    parse_netstat_ports as fn(&str) -> Vec<PortInfo>,
                )
            }
            Some(tool) => return Err(format!("Unsupported network tool: {tool}")),
            None => {
                return Err(
                    "No supported network socket tool is available on this server".to_string(),
                )
            }
        };
        Ok(page(parser(&output), limit))
    })
}

fn parse_load_averages(value: &str) -> [f64; 3] {
    let fields: Vec<f64> = value
        .split_whitespace()
        .take(3)
        .filter_map(|value| value.parse().ok())
        .collect();
    [
        fields.first().copied().unwrap_or(0.0),
        fields.get(1).copied().unwrap_or(0.0),
        fields.get(2).copied().unwrap_or(0.0),
    ]
}

fn parse_cpu_utilization(before: &str, after: &str) -> f64 {
    let parse_row = |value: &str| {
        value
            .split_whitespace()
            .filter_map(|field| field.parse::<u64>().ok())
            .collect::<Vec<_>>()
    };
    let before = parse_row(before);
    let after = parse_row(after);
    if before.len() < 5 || after.len() < 5 {
        return 0.0;
    }
    let total_a: u64 = before.iter().sum();
    let total_b: u64 = after.iter().sum();
    let idle_a = before.get(3).copied().unwrap_or(0) + before.get(4).copied().unwrap_or(0);
    let idle_b = after.get(3).copied().unwrap_or(0) + after.get(4).copied().unwrap_or(0);
    let total = total_b.saturating_sub(total_a);
    if total == 0 {
        0.0
    } else {
        ((total.saturating_sub(idle_b.saturating_sub(idle_a))) as f64 / total as f64 * 100.0)
            .clamp(0.0, 100.0)
    }
}

fn parse_memory(value: &str) -> MemoryStats {
    let mut total = 0;
    let mut available = 0;
    let mut free = 0;
    let mut buffers = 0;
    let mut cached = 0;
    let mut reclaimable = 0;
    let mut shared = 0;
    for line in value.lines() {
        let mut fields = line.split_whitespace();
        let Some(label) = fields.next() else { continue };
        let amount = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024;
        match label {
            "MemTotal:" => total = amount,
            "MemAvailable:" => available = amount,
            "MemFree:" => free = amount,
            "Buffers:" => buffers = amount,
            "Cached:" => cached = amount,
            "SReclaimable:" => reclaimable = amount,
            "Shmem:" => shared = amount,
            _ => {}
        }
    }
    if available == 0 {
        available = free
            .saturating_add(buffers)
            .saturating_add(cached)
            .saturating_add(reclaimable)
            .saturating_sub(shared)
            .min(total);
    }
    let used = total.saturating_sub(available);
    MemoryStats {
        used_bytes: used,
        free_bytes: available,
        total_bytes: total,
        percent: if total == 0 {
            0.0
        } else {
            used as f64 / total as f64 * 100.0
        },
    }
}

fn parse_swap(value: &str) -> SwapStats {
    let mut total = 0;
    let mut free = 0;
    for line in value.lines() {
        let mut fields = line.split_whitespace();
        let Some(label) = fields.next() else { continue };
        let amount = fields
            .next()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024;
        match label {
            "SwapTotal:" => total = amount,
            "SwapFree:" => free = amount,
            _ => {}
        }
    }
    let used = total.saturating_sub(free);
    SwapStats {
        used_bytes: used,
        total_bytes: total,
        percent: if total == 0 {
            0.0
        } else {
            used as f64 / total as f64 * 100.0
        },
    }
}

fn parse_disks(value: &str) -> Vec<DiskUsage> {
    value
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 6 {
                return None;
            }
            let total = fields[1].parse::<u64>().ok()? * 1024;
            let used = fields[2].parse::<u64>().ok()? * 1024;
            let available = fields[3].parse::<u64>().ok()? * 1024;
            let percent = fields[4].trim_end_matches('%').parse().unwrap_or(0.0);
            Some(DiskUsage {
                filesystem: fields[0].to_string(),
                total_bytes: total,
                used_bytes: used,
                available_bytes: available,
                percent,
                mount: fields[5..].join(" "),
            })
        })
        .filter(|disk: &DiskUsage| disk.total_bytes > 0)
        .take(20)
        .collect()
}

fn parse_interfaces(value: &str) -> Vec<NetworkInterface> {
    let mut result: Vec<NetworkInterface> = Vec::new();
    for line in value.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 4 {
            continue;
        }
        let Some(name) = fields.get(1) else { continue };
        let Some(kind_index) = fields
            .iter()
            .position(|field| *field == "inet" || *field == "inet6")
        else {
            continue;
        };
        let Some(address) = fields.get(kind_index + 1) else {
            continue;
        };
        if let Some(item) = result.iter_mut().find(|item| item.name == *name) {
            item.addresses.push((*address).to_string());
        } else {
            result.push(NetworkInterface {
                name: (*name).to_string(),
                addresses: vec![(*address).to_string()],
            });
        }
    }
    result
}

fn parse_ss_ports(value: &str) -> Vec<PortInfo> {
    value
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 5 {
                return None;
            }
            let process = fields
                .get(6..)
                .map(|items| items.join(" "))
                .unwrap_or_default();
            let pid = process
                .split("pid=")
                .nth(1)
                .and_then(|value| {
                    value
                        .split(|character: char| !character.is_ascii_digit())
                        .next()
                })
                .and_then(|value| value.parse().ok());
            Some(PortInfo {
                protocol: fields[0].to_string(),
                state: fields[1].to_string(),
                local_address: fields[4.min(fields.len() - 1)].to_string(),
                remote_address: fields[5.min(fields.len() - 1)].to_string(),
                process,
                pid,
            })
        })
        .collect()
}

fn parse_netstat_ports(value: &str) -> Vec<PortInfo> {
    value
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 5 || (!fields[0].starts_with("tcp") && !fields[0].starts_with("udp"))
            {
                return None;
            }
            let (state, process_start) =
                if fields.get(5).is_some_and(|value| is_socket_state(value)) {
                    (fields[5].to_string(), 6)
                } else {
                    ("—".to_string(), 5)
                };
            let process = fields
                .get(process_start..)
                .map(|items| items.join(" "))
                .unwrap_or_default();
            Some(PortInfo {
                protocol: fields[0].to_string(),
                state,
                local_address: fields[3].to_string(),
                remote_address: fields[4].to_string(),
                pid: parse_netstat_pid(&process),
                process,
            })
        })
        .collect()
}

fn is_socket_state(value: &str) -> bool {
    matches!(
        value,
        "LISTEN"
            | "ESTABLISHED"
            | "SYN_SENT"
            | "SYN_RECV"
            | "FIN_WAIT1"
            | "FIN_WAIT2"
            | "TIME_WAIT"
            | "CLOSE_WAIT"
            | "LAST_ACK"
            | "CLOSING"
            | "CLOSED"
            | "UNKNOWN"
    )
}

fn parse_netstat_pid(process: &str) -> Option<u32> {
    process
        .split_once("pid=")
        .map(|(_, value)| value)
        .or_else(|| process.split('/').next())
        .and_then(|value| {
            value
                .split(|character: char| !character.is_ascii_digit())
                .find(|value| !value.is_empty())
        })
        .and_then(|value| value.parse().ok())
}

fn validate_unit_name(value: &str) -> Result<(), String> {
    if value.trim().is_empty()
        || value.chars().any(|character| {
            character.is_whitespace() || character == ';' || character == '&' || character == '|'
        })
    {
        return Err("Invalid systemd service name".to_string());
    }
    Ok(())
}

fn journal_grep_pattern(value: &str) -> String {
    let mut pattern = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(
            character,
            '\\' | '.' | '^' | '$' | '|' | '(' | ')' | '[' | ']' | '{' | '}' | '*' | '+' | '?'
        ) {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern
}

pub(crate) fn docker_since_argument(since: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = since.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value
        .chars()
        .any(|character| matches!(character, '\0' | '\n' | '\r'))
    {
        return Err("Invalid log time filter".to_string());
    }
    let value = match value {
        "1 hour ago" => "1h".to_string(),
        "today" => "today".to_string(),
        _ => value.to_string(),
    };
    Ok(Some(value))
}

pub(crate) fn docker_since_shell_argument(since: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = docker_since_argument(since)? else {
        return Ok(None);
    };
    if value == "today" {
        return Ok(Some(
            "\"$(date '+%Y-%m-%dT00:00:00%z' | sed 's/\\([+-][0-9][0-9]\\)\\([0-9][0-9]\\)$/\\1:\\2/')\""
                .to_string(),
        ));
    }
    Ok(Some(quote_shell(&value)))
}

fn docker_logs_command(
    runtime: &str,
    container: &str,
    lines: u32,
    since: Option<&str>,
) -> Result<String, String> {
    let mut command = format!("{runtime} logs --tail {}", lines.clamp(1, 5000));
    if let Some(since) = docker_since_shell_argument(since)? {
        command.push_str(&format!(" --since {since}"));
    }
    command.push_str(&format!(" {}", quote_shell(container)));
    Ok(command)
}

/// Читает журнал или описание через Docker или Podman с правами, которые
/// нужны этой среде.
fn run_container_log_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    command: &str,
) -> Result<String, String> {
    let output = container_runtime::run(
        client,
        profile,
        store,
        runtime,
        command,
        Some(MAX_LOG_OUTPUT_BYTES),
        COMMAND_TIMEOUT,
    )?;
    if output.exit_code == 0 {
        Ok(bounded_output(output.stdout))
    } else {
        Err(command_error(&output))
    }
}

/// Читает журнал сначала от пользователя соединения, при отказе — от root.
/// Повтор допустим, потому что команда только читает.
fn run_log_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    command: &str,
) -> Result<String, String> {
    let output = client.exec_bounded(command, MAX_LOG_OUTPUT_BYTES)?;
    if output.exit_code == 0 {
        Ok(bounded_output(output.stdout))
    } else if is_permission_error(&output) {
        execute_privileged_bounded(client, profile, store, command, MAX_LOG_OUTPUT_BYTES)
            .map(bounded_output)
    } else {
        Err(command_error(&output))
    }
}

/// Читает страницу ресурсов Docker или Podman одним скриптом: список и, для
/// контейнеров, нагрузку.
fn docker_collection(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    section: &str,
    offset: usize,
    limit: usize,
) -> Result<(String, String), String> {
    let offset = offset.to_string();
    let limit = limit.to_string();
    let output = container_runtime::run_script(
        client,
        profile,
        store,
        runtime,
        DOCKER_COLLECTION_SCRIPT,
        &[&runtime.program, section, &offset, &limit],
        MAX_DOCKER_PAGE_OUTPUT_BYTES,
    )?;
    let (items, stats) = parse_docker_collection(&output)?;
    Ok((items.to_string(), stats.to_string()))
}

fn parse_docker_collection(output: &str) -> Result<(&str, &str), String> {
    let items_start = output
        .strip_prefix(DOCKER_ITEMS_MARKER)
        .and_then(|value| value.strip_prefix('\n'))
        .ok_or_else(|| "The container runtime returned an invalid resource response".to_string())?;
    let stats_marker = format!("\n{DOCKER_STATS_MARKER}\n");
    items_start
        .split_once(&stats_marker)
        .ok_or_else(|| "The container runtime returned an incomplete resource response".to_string())
}

fn parse_docker_containers(output: &str) -> Vec<ContainerInfo> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            Some(ContainerInfo {
                id: json_text_any(&value, &["ID", "Id"]),
                name: json_text_any(&value, &["Names", "Name"]),
                image: json_text(&value, "Image"),
                state: json_text(&value, "State"),
                status: json_text(&value, "Status"),
                ports: json_text(&value, "Ports"),
                cpu_percent: None,
                memory_usage_bytes: None,
                memory_limit_bytes: None,
                memory_percent: None,
                network_rx_bytes: None,
                network_tx_bytes: None,
                block_read_bytes: None,
                block_write_bytes: None,
            })
        })
        .collect()
}

fn parse_docker_stats(output: &str) -> Vec<ContainerInfo> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            let mem = json_text(&value, "MemUsage");
            let net = json_text(&value, "NetIO");
            let block = json_text(&value, "BlockIO");
            let (memory_usage_bytes, memory_limit_bytes) = parse_pair_sizes(&mem);
            let (network_rx_bytes, network_tx_bytes) = parse_pair_sizes(&net);
            let (block_read_bytes, block_write_bytes) = parse_pair_sizes(&block);
            Some(ContainerInfo {
                id: json_text_any(&value, &["ID", "Id"]),
                name: json_text_any(&value, &["Name", "Names"]),
                image: String::new(),
                state: String::new(),
                status: String::new(),
                ports: String::new(),
                cpu_percent: parse_percent(&json_text_any(&value, &["CPUPerc", "CPU"])),
                memory_usage_bytes,
                memory_limit_bytes,
                memory_percent: parse_percent(&json_text(&value, "MemPerc")),
                network_rx_bytes,
                network_tx_bytes,
                block_read_bytes,
                block_write_bytes,
            })
        })
        .collect()
}

fn parse_docker_images(output: &str) -> Vec<DockerImage> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            Some(DockerImage {
                id: json_text_any(&value, &["ID", "Id"]),
                repository: json_text(&value, "Repository"),
                tag: json_text(&value, "Tag"),
                size: json_text(&value, "Size"),
                created: json_text_any(&value, &["CreatedSince", "CreatedAt", "Created"]),
            })
        })
        .collect()
}

fn parse_docker_volumes(output: &str) -> Vec<DockerVolume> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            Some(DockerVolume {
                name: json_text(&value, "Name"),
                driver: json_text(&value, "Driver"),
                mountpoint: String::new(),
            })
        })
        .collect()
}

fn parse_docker_networks(output: &str) -> Vec<DockerNetwork> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            Some(DockerNetwork {
                id: json_text_any(&value, &["ID", "Id"]),
                name: json_text(&value, "Name"),
                driver: json_text(&value, "Driver"),
                scope: json_text(&value, "Scope"),
            })
        })
        .collect()
}

fn json_text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn json_text_any(value: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .unwrap_or_default()
        .to_string()
}

fn parse_percent(value: &str) -> Option<f64> {
    value.trim().trim_end_matches('%').parse().ok()
}

fn parse_pair_sizes(value: &str) -> (Option<u64>, Option<u64>) {
    let values: Vec<Option<u64>> = value.split('/').take(2).map(parse_human_size).collect();
    (
        values.first().copied().flatten(),
        values.get(1).copied().flatten(),
    )
}

fn parse_human_size(value: &str) -> Option<u64> {
    let value = value.trim().replace(' ', "");
    let lower = value.to_ascii_lowercase();
    let suffixes = [
        ("tib", 1024_f64.powi(4)),
        ("tb", 1000_f64.powi(4)),
        ("gib", 1024_f64.powi(3)),
        ("gb", 1000_f64.powi(3)),
        ("mib", 1024_f64.powi(2)),
        ("mb", 1000_f64.powi(2)),
        ("kib", 1024_f64),
        ("kb", 1000_f64),
        ("b", 1_f64),
    ];
    let (number, multiplier) = suffixes
        .iter()
        .find_map(|(suffix, multiplier)| {
            lower
                .strip_suffix(suffix)
                .map(|number| (number, *multiplier))
        })
        .unwrap_or((lower.as_str(), 1_f64));
    number
        .parse::<f64>()
        .ok()
        .map(|number| (number * multiplier) as u64)
}

pub fn list_files(
    store: &Store,
    server_id: &str,
    request: &RemotePathRequest,
    operation_id: Option<&str>,
) -> Result<Page<RemoteFile>, String> {
    let path = remote_path(&request.path)?;
    with_client(store, server_id, operation_id, |client, _profile| {
        client.check_cancelled()?;
        let sftp = client.sftp()?;
        let mut directory = sftp
            .opendir(&path)
            .map_err(|error| format!("Could not list {}: {error}", path.display()))?;
        let limit = page_limit(request.limit);
        let mut visible_index = 0_usize;
        let mut result = Vec::with_capacity(limit.saturating_add(1));
        loop {
            client.check_cancelled()?;
            let (filename, stat) = match directory.readdir() {
                Ok(entry) => entry,
                // libssh2 сообщает о конце каталога кодом LIBSSH2_ERROR_FILE.
                Err(error) if error.code() == ErrorCode::Session(-16) => break,
                Err(error) => return Err(format!("Could not list {}: {error}", path.display())),
            };
            if filename == Path::new(".") || filename == Path::new("..") {
                continue;
            }
            let Some(name) = filename
                .file_name()
                .map(|value| value.to_string_lossy().to_string())
            else {
                continue;
            };
            let hidden = name.starts_with('.');
            if hidden && !request.show_hidden {
                continue;
            }
            if visible_index < request.offset {
                visible_index += 1;
                continue;
            }
            result.push(remote_file(path.join(filename), stat, hidden));
            visible_index += 1;
            if result.len() > limit {
                break;
            }
        }
        Ok(page(result, limit))
    })
}

pub fn log_files(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<String>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let sftp = client.sftp()?;
        let mut pending = std::collections::VecDeque::from([(PathBuf::from("/var/log"), 0_u8)]);
        let mut files = Vec::new();
        while let Some((path, depth)) = pending.pop_front() {
            client.check_cancelled()?;
            let Ok(mut directory) = sftp.opendir(&path) else {
                if depth == 0 {
                    return Err("The remote /var/log directory is unavailable".to_string());
                }
                continue;
            };
            loop {
                client.check_cancelled()?;
                let (filename, stat) = match directory.readdir() {
                    Ok(entry) => entry,
                    Err(error) if error.code() == ErrorCode::Session(-16) => break,
                    Err(_) => break,
                };
                if filename == Path::new(".") || filename == Path::new("..") {
                    continue;
                }
                let full_path = path.join(filename);
                if is_directory(stat.perm) {
                    if depth < 4 {
                        pending.push_back((full_path, depth + 1));
                    }
                } else {
                    files.push(full_path.to_string_lossy().to_string());
                    if files.len() >= 500 {
                        pending.clear();
                        break;
                    }
                }
            }
        }
        files.sort();
        Ok(files)
    })
}

pub fn file_action(
    store: &Store,
    server_id: &str,
    action: &str,
    path: &str,
    target: Option<String>,
    mode: Option<String>,
    operation_id: Option<&str>,
) -> Result<(), String> {
    let path = remote_path(path)?;
    if action == "delete" {
        check_deletable(&path)?;
    }
    with_client(store, server_id, operation_id, |client, profile| {
        client.check_cancelled()?;
        let cancellation = client.cancellation_token();
        let sftp = client.sftp()?;
        let result = match action {
            "mkdir" => sftp
                .mkdir(&path, 0o755)
                .map_err(|error| format!("Could not create folder: {error}")),
            "touch" => {
                let _ = sftp
                    .create(&path)
                    .map_err(|error| format!("Could not create file: {error}"))?;
                Ok(())
            }
            "rename" => {
                let target = target
                    .as_deref()
                    .ok_or_else(|| "Choose a new name".to_string())?;
                let destination = path.parent().unwrap_or(Path::new("/")).join(target);
                sftp.rename(&path, &destination, Some(RenameFlags::OVERWRITE))
                    .map_err(|error| format!("Could not rename file: {error}"))
            }
            "delete" => delete_remote(&sftp, &path, cancellation.as_ref()),
            "chmod" => {
                let mode = mode
                    .as_deref()
                    .ok_or_else(|| "Enter a permission mode such as 644".to_string())?;
                // Только права: по прежнему размеру сервер обрезал бы файл, в
                // который сейчас пишут.
                sftp.setstat(
                    &path,
                    FileStat {
                        perm: Some(parse_mode(mode)?),
                        size: None,
                        uid: None,
                        gid: None,
                        atime: None,
                        mtime: None,
                    },
                )
                .map_err(|error| format!("Could not change permissions: {error}"))
            }
            "chown" => {
                let owner = target
                    .as_deref()
                    .ok_or_else(|| "Enter an owner as uid:gid".to_string())?;
                let mut fields = owner.split(':');
                let uid = fields
                    .next()
                    .filter(|value| value.chars().all(|character| character.is_ascii_digit()))
                    .ok_or_else(|| "Owner must use numeric uid:gid values".to_string())?;
                let gid = fields
                    .next()
                    .filter(|value| value.chars().all(|character| character.is_ascii_digit()))
                    .ok_or_else(|| "Owner must use numeric uid:gid values".to_string())?;
                if fields.next().is_some() {
                    return Err("Owner must use uid:gid".to_string());
                }
                execute_privileged(
                    client,
                    profile,
                    store,
                    &format!("chown {uid}:{gid} {}", quote_shell(&path.to_string_lossy())),
                )
                .map(|_| ())
            }
            _ => Err("Unsupported file action".to_string()),
        };
        result?;
        ensure_not_cancelled(cancellation.as_ref())
    })
}

/// Читает права в восьмеричной записи: `644`, `0755`, `000`.
fn parse_mode(text: &str) -> Result<u32, String> {
    let text = text.trim();
    // `from_str_radix` принимает и знак `+`.
    let is_octal = text.bytes().all(|byte| matches!(byte, b'0'..=b'7'));
    u32::from_str_radix(text, 8)
        .ok()
        .filter(|mode| is_octal && *mode <= 0o7777)
        .ok_or_else(|| "Permission mode must be octal, such as 644 or 755".to_string())
}

fn remote_file(path: PathBuf, stat: FileStat, hidden: bool) -> RemoteFile {
    let kind = match stat.perm.unwrap_or(0) & 0o170000 {
        0o040000 => "directory",
        0o120000 => "symlink",
        _ => "file",
    };
    RemoteFile {
        name: path
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string_lossy().to_string()),
        path: path.to_string_lossy().to_string(),
        kind: kind.to_string(),
        size_bytes: stat.size.unwrap_or(0),
        modified_at: stat.mtime.map(|value| value as i64),
        permissions: stat.perm.map(permissions_string),
        uid: stat.uid,
        gid: stat.gid,
        hidden,
    }
}

fn permissions_string(value: u32) -> String {
    let chars = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    chars
        .iter()
        .map(|(bit, character)| if value & bit != 0 { *character } else { '-' })
        .collect()
}

/// Проверяет, что путь можно отдавать на удаление. Проверка стоит в бэкенде,
/// хотя интерфейс таких путей не отправляет: удаление рекурсивное и
/// необратимое.
///
/// Отклоняется корень `/` и путь с косой чертой в конце. С такой чертой
/// `lstat` проходит сквозь символическую ссылку, и вместо ссылки стёрлось бы
/// содержимое каталога, на который она ведёт.
fn check_deletable(path: &Path) -> Result<(), String> {
    let named = path
        .components()
        .any(|component| matches!(component, std::path::Component::Normal(_)));
    if !named {
        return Err("The root folder of the server cannot be deleted".to_string());
    }
    if path.to_string_lossy().ends_with('/') {
        return Err(format!(
            "The path to delete must not end with a slash: {}",
            path.display()
        ));
    }
    Ok(())
}

/// Удаляет файл или каталог со всем содержимым через SFTP.
///
/// Путь проверяется через `lstat`: символическая ссылка удаляется сама, а то,
/// на что она ведёт, остаётся. Путь должен пройти `check_deletable`. Удаление не атомарно: отмена или ошибка
/// оставляют каталог удалённым наполовину.
fn delete_remote(
    sftp: &ssh2::Sftp,
    path: &Path,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<(), String> {
    ensure_not_cancelled(cancellation)?;
    let stat = sftp
        .lstat(path)
        .map_err(|error| format!("Could not inspect remote path: {error}"))?;
    if is_directory(stat.perm) {
        for (child, _) in sftp
            .readdir(path)
            .map_err(|error| format!("Could not read remote folder: {error}"))?
        {
            ensure_not_cancelled(cancellation)?;
            delete_remote(sftp, &path.join(child), cancellation)?;
        }
        sftp.rmdir(path)
            .map_err(|error| format!("Could not delete remote folder: {error}"))
    } else {
        sftp.unlink(path)
            .map_err(|error| format!("Could not delete remote file: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Косая черта в конце провела бы удаление сквозь ссылку.
    #[test]
    fn a_path_ending_with_a_slash_is_never_deleted() {
        assert!(check_deletable(Path::new("/srv/link/")).is_err());
        assert!(check_deletable(Path::new("/srv/link//")).is_err());
    }

    /// Корень удалить нельзя, как бы он ни был записан.
    #[test]
    fn the_root_folder_is_never_deleted() {
        assert!(check_deletable(Path::new("/")).is_err());
        assert!(check_deletable(Path::new("//")).is_err());
        assert!(check_deletable(Path::new("/srv")).is_ok());
        assert!(check_deletable(Path::new("/srv/data ")).is_ok());
    }

    /// Права читаются как восьмеричное число, включая полный запрет.
    #[test]
    fn permission_modes_are_octal() {
        for (text, mode) in [
            ("644", 0o644),
            (" 0755 ", 0o755),
            ("000", 0),
            ("0", 0),
            ("7777", 0o7777),
        ] {
            assert_eq!(parse_mode(text), Ok(mode), "{text}");
        }
        for text in ["", " ", "89", "abc", "10000", "-644", "+644", "6 4 4"] {
            assert!(parse_mode(text).is_err(), "{text}");
        }
    }
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::container_runtime::live_tests::FakeDocker;
    use crate::remote_write::live_tests::{connect, firewall_server_turn, sh, workspace};
    use crate::ssh::live_tests::Live;
    use crate::ssh::SshClient;
    use crate::sudo::live_tests::{root_client, LiveAccount, PASSWORD};

    /// Удаление каталога с пробелом на конце имени не трогает соседний каталог
    /// без пробела (пункт 1.7 аудита).
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_deleting_a_name_with_a_trailing_space_spares_its_neighbour() {
        let mut client = connect();
        let dir = workspace(&mut client, "delete-exact");
        sh(
            &mut client,
            &format!("mkdir '{dir}/data' '{dir}/data ' && echo keep > '{dir}/data/a' && echo drop > '{dir}/data /a'"),
        );
        let path = remote_path(&format!("{dir}/data ")).unwrap();
        check_deletable(&path).unwrap();
        let sftp = client.sftp().unwrap();
        delete_remote(&sftp, &path, None).unwrap();
        drop(sftp);
        assert_eq!(sh(&mut client, &format!("ls -A '{dir}' | wc -l")), "1");
        assert_eq!(sh(&mut client, &format!("cat '{dir}/data/a'")), "keep");
        assert_eq!(
            sh(
                &mut client,
                &format!("test -e '{dir}/data ' && echo there || echo gone")
            ),
            "gone"
        );
    }

    /// Удаление ссылки на каталог убирает только саму ссылку, а её путь с
    /// косой чертой в конце отклоняется.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_deleting_a_link_spares_the_folder_it_points_to() {
        let mut client = connect();
        let dir = workspace(&mut client, "delete-link");
        sh(
            &mut client,
            &format!("mkdir '{dir}/target' && echo keep > '{dir}/target/a' && ln -s '{dir}/target' '{dir}/link'"),
        );
        assert!(check_deletable(&remote_path(&format!("{dir}/link/")).unwrap()).is_err());
        let path = remote_path(&format!("{dir}/link")).unwrap();
        check_deletable(&path).unwrap();
        let sftp = client.sftp().unwrap();
        delete_remote(&sftp, &path, None).unwrap();
        drop(sftp);
        assert_eq!(sh(&mut client, &format!("ls -A '{dir}'")), "target");
        assert_eq!(sh(&mut client, &format!("cat '{dir}/target/a'")), "keep");
    }

    /// Смена прав не трогает содержимое: файл, в который пишут, не теряет строк,
    /// а права каталога меняются без ошибки.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_changing_permissions_touches_nothing_else() {
        let mut client = connect();
        let dir = workspace(&mut client, "chmod");
        let live = Live::new();
        let server = live.trusted_server(2221);
        let chmod = |name: &str, mode: &str| {
            let path = format!("{dir}/{name}");
            let mode = Some(mode.to_string());
            file_action(&live.store, &server.id, "chmod", &path, None, mode, None)
        };
        let mode_of =
            |client: &mut SshClient, name: &str| sh(client, &format!("stat -c %a '{dir}/{name}'"));
        sh(
            &mut client,
            &format!("mkdir '{dir}/folder' && echo old > '{dir}/quiet' && touch -d '2020-01-01 00:00:00' '{dir}/quiet'"),
        );
        assert_eq!(chmod("folder", "700"), Ok(()));
        assert_eq!(mode_of(&mut client, "folder"), "700");
        assert!(chmod("quiet", "89").is_err());
        assert_eq!(chmod("quiet", "000"), Ok(()));
        assert_eq!(mode_of(&mut client, "quiet"), "0");
        assert!(sh(&mut client, &format!("stat -c %y '{dir}/quiet'")).starts_with("2020-01-01"));

        sh(
            &mut client,
            &format!("touch '{dir}/run'; (i=0; while [ -e '{dir}/run' ]; do i=$((i+1)); echo $i; done >> '{dir}/log') >/dev/null 2>&1 & sleep 0.3"),
        );
        for _ in 0..10 {
            assert_eq!(chmod("log", "640"), Ok(()));
        }
        sh(&mut client, &format!("rm '{dir}/run'; sleep 0.3"));
        let gaps = format!(
            "awk '$1 != last + 1 {{ n++ }} {{ last = $1 }} END {{ print n + 0 }}' '{dir}/log'"
        );
        assert_eq!(sh(&mut client, &gaps), "0", "lines were lost");
    }

    /// Контейнер создаётся один раз с нужными правами, даже если программа в
    /// нём написала «Permission denied».
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_container_is_created_only_once() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        let input: DockerCreateInput = serde_json::from_value(serde_json::json!({
            "image": "app", "command": "write", "detached": false,
            "ports": [], "environment": [], "volumes": [], "networks": [],
        }))
        .unwrap();
        for (mode, user, runs_as) in [
            ("open", "fwadmin", "fwadmin"),
            ("closed", "fwadmin", "root"),
            ("closed", "fwpass", "root"),
        ] {
            docker.mode(mode);
            let mut live = LiveAccount::connect(user, PASSWORD);
            let error =
                create_container(&mut live.client, &live.profile, &live.store, &input).unwrap_err();
            assert_eq!(error, "sh: /data: Permission denied", "{mode} {user}");
            assert_eq!(
                docker.calls(" run "),
                [format!("{runs_as} run app sh -lc write")]
            );
        }

        // Служба не отвечает: действие не запускается.
        docker.mode("stopped");
        let mut live = LiveAccount::connect("fwadmin", PASSWORD);
        let error =
            create_container(&mut live.client, &live.profile, &live.store, &input).unwrap_err();
        assert!(error.contains("failed to connect"), "{error}");
        assert!(docker.calls(" run ").is_empty());
    }

    /// Свой процесс завершается от пользователя, чужой — от root, а об
    /// отсутствующем говорится прямо, даже без пароля sudo.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_signal_is_sent_with_the_needed_rights() {
        let _turn = firewall_server_turn();
        let mut root = root_client();
        for user in ["fwadmin", "fwpass"] {
            let mut live = LiveAccount::connect(user, PASSWORD);
            let start = "sleep 300 >/dev/null 2>&1 & echo $!";
            let own = sh(&mut live.client, start).parse::<u32>().unwrap();
            let foreign = sh(&mut root, start).parse::<u32>().unwrap();
            for pid in [own, foreign] {
                send_signal(&mut live.client, &live.profile, &live.store, pid, true).unwrap();
                let state =
                    format!("grep -s '^State:' /proc/{pid}/status | grep -v Z || echo gone");
                assert_eq!(sh(&mut root, &state), "gone", "{user}");
            }
        }
        let mut live = LiveAccount::connect("fwpass", "not-the-password");
        let error = send_signal(
            &mut live.client,
            &live.profile,
            &live.store,
            4_000_000,
            false,
        )
        .unwrap_err();
        assert!(error.contains("no process"), "{error}");
    }
}
