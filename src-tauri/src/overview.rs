//! Раздел «Обзор»: подключение к серверу и сводка о нём.
//!
//! Сведения собирает один скрипт, `scripts/overview.sh`; здесь разбирается его
//! вывод.

use crate::models::*;
use crate::ssh::{parse_capabilities_probe, with_client};
use crate::storage::Store;
use chrono::Utc;
use std::collections::HashMap;

/// Предел вывода `OVERVIEW_SCRIPT`.
const MAX_OVERVIEW_OUTPUT_BYTES: usize = 256 * 1024;
/// Строка, с которой начинается раздел в выводе `OVERVIEW_SCRIPT`.
const OVERVIEW_SECTION_MARKER: &str = "__SERVMGRBOX_OVERVIEW_V1__";
/// Скрипт сбора сведений.
const OVERVIEW_SCRIPT: &str = include_str!("scripts/overview.sh");

/// Проверяет, что к серверу можно подключиться и войти.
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

/// Собирает обзор сервера одним скриптом. Заодно запоминает возможности сервера,
/// чтобы другие разделы не выясняли их снова.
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

/// Делит вывод скрипта на разделы по маркерам.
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

/// Текст раздела; пустой, если раздела нет.
fn section<'a>(sections: &'a HashMap<String, String>, name: &str) -> &'a str {
    sections.get(name).map(String::as_str).unwrap_or_default()
}

/// Читает раздел из строк «ключ, табуляция, значение».
fn parse_keyed_section(value: &str) -> HashMap<&str, &str> {
    value
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect()
}

/// Средняя нагрузка за 1, 5 и 15 минут. Нечитаемое считается нулём.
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

/// Загрузка процессора в процентах между двумя замерами `/proc/stat`. Простоем
/// считаются четвёртое и пятое поля: idle и iowait.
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

/// Читает память из `/proc/meminfo`. На ядрах без `MemAvailable` доступная память
/// оценивается по остальным строкам.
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

/// Читает подкачку из `/proc/meminfo`.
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

/// Читает `df -P`: до двадцати файловых систем ненулевого размера.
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

/// Читает `ip -o addr`: адреса каждого интерфейса.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Вывод скрипта делится на разделы, а строки до первого маркера и
    /// неизвестный раздел ничего не ломают.
    #[test]
    fn the_overview_is_split_into_sections() {
        let output = "motd\n\n__SERVMGRBOX_OVERVIEW_V1__profile\nhostname\tweb\nkernel\t6.1\n\n__SERVMGRBOX_OVERVIEW_V1__uptime\n169330\n";
        let sections = parse_overview_sections(output);
        let profile = parse_keyed_section(section(&sections, "profile"));
        assert_eq!(profile.get("hostname"), Some(&"web"));
        assert_eq!(profile.get("kernel"), Some(&"6.1"));
        assert_eq!(section(&sections, "uptime"), "169330\n");
        assert_eq!(section(&sections, "missing"), "");
    }

    /// Память считается по `MemAvailable`, а на старых ядрах — по сумме
    /// свободной, буферов и кеша без общей.
    #[test]
    fn memory_is_read_with_and_without_the_available_line() {
        let memory = parse_memory(
            "MemTotal:        6044512 kB\nMemFree:          397316 kB\nMemAvailable:    1743824 kB\nBuffers:          135576 kB\nCached:          1175656 kB\nSwapCached:        23448 kB\nShmem:            147488 kB\nSReclaimable:     378096 kB\n",
        );
        assert_eq!(memory.total_bytes, 6_044_512 * 1024);
        assert_eq!(memory.free_bytes, 1_743_824 * 1024);
        assert_eq!(memory.used_bytes, (6_044_512 - 1_743_824) * 1024);
        assert!((memory.percent - 71.15).abs() < 0.01, "{}", memory.percent);
        let old = parse_memory(
            "MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 200 kB\nShmem: 30 kB\nSReclaimable: 20 kB\n",
        );
        assert_eq!(old.free_bytes, 340 * 1024);
        assert_eq!(parse_memory("").percent, 0.0);
    }

    /// Подкачка, в том числе отсутствующая.
    #[test]
    fn swap_is_read() {
        let swap = parse_swap("SwapCached: 23448 kB\nSwapTotal: 1000 kB\nSwapFree: 750 kB\n");
        assert_eq!(
            (swap.total_bytes, swap.used_bytes),
            (1000 * 1024, 250 * 1024)
        );
        assert_eq!(swap.percent, 25.0);
        assert_eq!(parse_swap("MemTotal: 5 kB\n").percent, 0.0);
    }

    /// Загрузка процессора — доля времени не в простое между двумя замерами.
    #[test]
    fn cpu_load_is_the_share_of_busy_time() {
        let load = parse_cpu_utilization("100 0 100 700 100 0 0 0", "150 0 110 720 120 0 0 0");
        assert_eq!(load, 60.0);
        assert_eq!(parse_cpu_utilization("1 2 3 4 5", "1 2 3 4 5"), 0.0);
        assert_eq!(parse_cpu_utilization("", "1 2 3 4 5"), 0.0);
    }

    /// Диски из `df -P` BusyBox и GNU: пустые пропускаются, пробел в точке
    /// монтирования сохраняется.
    #[test]
    fn disks_are_read_from_df() {
        let disks = parse_disks(
            "Filesystem           1024-blocks    Used Available Capacity Mounted on\noverlay              128676020  24829456  97264036  20% /\nproc                         0         0         0   0% /proc\n/dev/sdb1                 1000       250       750      25% /mnt/my disk\nbroken line\n",
        );
        assert_eq!(disks.len(), 2);
        assert_eq!(disks[0].filesystem, "overlay");
        assert_eq!(disks[0].total_bytes, 128_676_020 * 1024);
        assert_eq!(disks[0].used_bytes, 24_829_456 * 1024);
        assert_eq!(disks[0].available_bytes, 97_264_036 * 1024);
        assert_eq!((disks[0].percent, disks[0].mount.as_str()), (20.0, "/"));
        assert_eq!(disks[1].mount, "/mnt/my disk");
    }

    /// Адреса одного интерфейса собираются вместе; вывод `hostname -I` не
    /// похож на `ip -o addr` и здесь ничего не даёт.
    #[test]
    fn interfaces_collect_their_addresses() {
        let interfaces = parse_interfaces(
            "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever\n1: lo    inet6 ::1/128 scope host \\       valid_lft forever preferred_lft forever\n11: eth0    inet 172.17.0.6/16 brd 172.17.255.255 scope global eth0\\       valid_lft forever preferred_lft forever\n",
        );
        assert_eq!(interfaces.len(), 2);
        assert_eq!(interfaces[0].name, "lo");
        assert_eq!(interfaces[0].addresses, ["127.0.0.1/8", "::1/128"]);
        assert_eq!(interfaces[1].name, "eth0");
        assert_eq!(interfaces[1].addresses, ["172.17.0.6/16"]);
        assert!(parse_interfaces("172.17.0.6 \n").is_empty());
    }

    /// Средняя нагрузка — первые три числа `/proc/loadavg`.
    #[test]
    fn load_averages_are_the_first_three_numbers() {
        assert_eq!(
            parse_load_averages("0.19 0.22 0.46 11/495 21"),
            [0.19, 0.22, 0.46]
        );
        assert_eq!(parse_load_averages(""), [0.0; 3]);
    }
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::ssh::live_tests::fw_server;
    use crate::sudo::live_tests::root_client;

    /// Обзор собирает все карточки с правдоподобными значениями.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_overview_has_every_card() {
        let _turn = firewall_server_turn();
        let (live, id) = fw_server();
        assert_eq!(
            super::connect(&live.store, &id, None).unwrap().server_id,
            id
        );
        let cards = dashboard(&live.store, &id, None).unwrap();
        let hostname = sh(&mut root_client(), "hostname");
        let mut seen = Vec::new();
        for card in cards {
            seen.push(match card {
                DashboardCard::Profile { summary } => {
                    assert_eq!(
                        (summary.server_id, summary.hostname),
                        (id.clone(), hostname.clone())
                    );
                    assert!(summary.os.starts_with("Alpine Linux"), "{}", summary.os);
                    assert_eq!(summary.capabilities.package_manager.as_deref(), Some("apk"));
                    "profile"
                }
                DashboardCard::Cpu {
                    cpu_percent,
                    cpu_cores,
                    ..
                } => {
                    assert!((0.0..=100.0).contains(&cpu_percent) && cpu_cores > 0);
                    "cpu"
                }
                DashboardCard::Memory { memory, .. } => {
                    assert!(memory.used_bytes > 0 && memory.used_bytes < memory.total_bytes);
                    "memory"
                }
                DashboardCard::Storage { disks } => {
                    assert!(disks.iter().any(|disk| disk.mount == "/"));
                    "storage"
                }
                DashboardCard::Uptime { uptime_seconds, .. } => {
                    assert!(uptime_seconds > 0);
                    "uptime"
                }
                DashboardCard::Network { interfaces } => {
                    assert!(!interfaces.is_empty());
                    "network"
                }
            });
        }
        assert_eq!(
            seen,
            ["profile", "cpu", "memory", "storage", "uptime", "network"]
        );
    }
}
