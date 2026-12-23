//! Раздел «Обзор»: подключение к серверу и сводка о нём.
//!
//! Сведения собирает один скрипт, `scripts/overview.sh`; здесь разбирается его
//! вывод. Чего сервер не сообщил, то остаётся `None`: заглушек вроде «unknown»
//! и нулей вместо неизвестного здесь нет, текст для этого случая пишет
//! интерфейс на своём языке.

use crate::models::*;
use crate::ssh::{detect_capabilities, with_client};
use crate::storage::Store;
use chrono::Utc;
use std::collections::HashMap;

/// Предел вывода `OVERVIEW_SCRIPT`.
const MAX_OVERVIEW_OUTPUT_BYTES: usize = 256 * 1024;
/// Строка, с которой начинается раздел в выводе `OVERVIEW_SCRIPT`.
const OVERVIEW_SECTION_MARKER: &str = "__SERVMGRBOX_OVERVIEW_V1__";
/// Скрипт сбора сведений.
const OVERVIEW_SCRIPT: &str = include_str!("scripts/overview.sh");

/// Подключается к серверу и выясняет, что на нём есть. Ответ запоминается у
/// соединения, поэтому остальные разделы возможности заново не выясняют.
pub fn connect(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ServerConnection, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        client.check_cancelled()?;
        let capabilities = detect_capabilities(client)?;
        Ok(ServerConnection {
            server_id: profile.id.clone(),
            connected_at: Utc::now().to_rfc3339(),
            capabilities,
        })
    })
}

/// Собирает обзор сервера одним скриптом. Ничего на сервере не меняет и не
/// требует root. Система и архитектура берутся из возможностей, которые
/// соединение уже знает или выяснит тут же.
pub fn overview(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ServerOverview, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        let capabilities = detect_capabilities(client)?;
        let output =
            client.exec_posix_script_bounded(OVERVIEW_SCRIPT, &[], MAX_OVERVIEW_OUTPUT_BYTES)?;
        Ok(parse_overview(&profile.id, &capabilities, &output))
    })
}

/// Складывает обзор из вывода скрипта и возможностей сервера.
fn parse_overview(
    server_id: &str,
    capabilities: &ServerCapabilities,
    output: &str,
) -> ServerOverview {
    let sections = parse_overview_sections(output);
    let profile = parse_keyed_section(section(&sections, "profile"));
    let cpu = parse_keyed_section(section(&sections, "cpu"));
    let mut uptime_lines = section(&sections, "uptime").lines();
    let uptime_seconds = uptime_lines
        .next()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|seconds| *seconds > 0);
    let load_averages = parse_load_averages(uptime_lines.next().unwrap_or_default());
    let before = cpu.get("before").copied().unwrap_or_default();
    let after = cpu.get("after").copied().unwrap_or_default();
    ServerOverview {
        server_id: server_id.to_string(),
        collected_at: Utc::now().to_rfc3339(),
        hostname: named(profile.get("hostname").copied()),
        os: capabilities.distro.clone(),
        kernel: named(profile.get("kernel").copied()),
        architecture: capabilities.architecture.clone(),
        cpu: CpuOverview {
            ticks: parse_cpu_ticks(after),
            percent: parse_cpu_utilization(before, after),
            cores: cpu
                .get("cores")
                .and_then(|value| value.trim().parse().ok())
                .filter(|cores| *cores > 0),
            model: named(cpu.get("model").copied()),
        },
        memory: parse_memory(section(&sections, "memory")),
        swap: parse_swap(section(&sections, "memory")),
        disks: parse_disks(section(&sections, "storage")),
        uptime_seconds,
        load_averages,
        interfaces: parse_network(section(&sections, "network")),
    }
}

/// Значение, названное сервером; пустое считается отсутствующим.
fn named(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Обзор в прежнем виде, списком карточек, для старого экрана. Там, где старый
/// экран ждёт значение, а сервер его не сообщил, стоят прежние заглушки.
/// Удаляется вместе со старым экраном обзора (изменение `overview-screen`).
pub fn dashboard(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<DashboardCard>, String> {
    let capabilities = connect(store, server_id, operation_id)?.capabilities;
    let overview = overview(store, server_id, operation_id)?;
    let unknown = || "unknown".to_string();
    Ok(vec![
        DashboardCard::Profile {
            summary: ConnectionSummary {
                server_id: overview.server_id.clone(),
                hostname: overview.hostname.unwrap_or_else(unknown),
                os: overview.os.unwrap_or_else(|| "Linux".to_string()),
                kernel: overview.kernel.unwrap_or_else(unknown),
                architecture: overview.architecture.unwrap_or_else(unknown),
                capabilities,
                connected_at: overview.collected_at,
            },
        },
        DashboardCard::Cpu {
            cpu_percent: overview.cpu.percent.unwrap_or(0.0),
            cpu_cores: overview.cpu.cores.unwrap_or(1),
            cpu_model: overview
                .cpu
                .model
                .unwrap_or_else(|| "Unknown CPU".to_string()),
        },
        DashboardCard::Memory {
            memory: overview.memory.unwrap_or_default(),
            swap: overview.swap.unwrap_or_default(),
        },
        DashboardCard::Storage {
            disks: overview.disks,
        },
        DashboardCard::Uptime {
            uptime_seconds: overview.uptime_seconds.unwrap_or(0),
            load_averages: overview.load_averages.unwrap_or([0.0; 3]),
        },
        DashboardCard::Network {
            interfaces: overview
                .interfaces
                .into_iter()
                .map(|interface| NetworkInterface {
                    name: interface.name.unwrap_or_else(|| "network".to_string()),
                    addresses: interface.addresses,
                })
                .collect(),
        },
    ])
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

/// Средняя нагрузка за 1, 5 и 15 минут из `/proc/loadavg`. `None`, если трёх
/// чисел в начале строки нет.
fn parse_load_averages(value: &str) -> Option<[f64; 3]> {
    let mut fields = value.split_whitespace().map(str::parse::<f64>);
    let mut next = || {
        fields
            .next()?
            .ok()
            .filter(|load| load.is_finite() && *load >= 0.0)
    };
    Some([next()?, next()?, next()?])
}

/// Счётчики времени процессора из строки `cpu` файла `/proc/stat` без её
/// первого слова. Простоем считаются четвёртое и пятое поля: idle и iowait.
/// `None`, если полей меньше пяти или среди них не число.
fn parse_cpu_ticks(row: &str) -> Option<CpuTicks> {
    let fields = row
        .split_whitespace()
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if fields.len() < 5 {
        return None;
    }
    let total = fields
        .iter()
        .try_fold(0u64, |sum, field| sum.checked_add(*field))?;
    let idle = fields[3].checked_add(fields[4])?;
    Some(CpuTicks {
        busy: total.checked_sub(idle)?,
        total,
    })
}

/// Загрузка процессора в процентах между двумя замерами `/proc/stat`. `None`,
/// если замера нет или между ними счётчики не выросли.
fn parse_cpu_utilization(before: &str, after: &str) -> Option<f64> {
    let before = parse_cpu_ticks(before)?;
    let after = parse_cpu_ticks(after)?;
    let total = after
        .total
        .checked_sub(before.total)
        .filter(|total| *total > 0)?;
    let busy = after.busy.saturating_sub(before.busy).min(total);
    Some(busy as f64 / total as f64 * 100.0)
}

/// Читает память из `/proc/meminfo`. На ядрах без `MemAvailable` доступная память
/// оценивается по остальным строкам. `None`, если общего объёма в выводе нет.
fn parse_memory(value: &str) -> Option<MemoryStats> {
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
    if total == 0 {
        return None;
    }
    let used = total.saturating_sub(available);
    Some(MemoryStats {
        used_bytes: used,
        free_bytes: available,
        total_bytes: total,
        percent: used as f64 / total as f64 * 100.0,
    })
}

/// Читает подкачку из `/proc/meminfo`. `None`, если строки `SwapTotal` нет:
/// сведений о подкачке не получено. Нулевой объём значит, что её нет.
fn parse_swap(value: &str) -> Option<SwapStats> {
    let mut total = None;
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
            "SwapTotal:" => total = Some(amount),
            "SwapFree:" => free = amount,
            _ => {}
        }
    }
    let total = total?;
    let used = total.saturating_sub(free);
    Some(SwapStats {
        used_bytes: used,
        total_bytes: total,
        percent: if total == 0 {
            0.0
        } else {
            used as f64 / total as f64 * 100.0
        },
    })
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

/// Сетевые интерфейсы сервера. Вывод `ip -o addr` даёт имена; без программы
/// `ip` скрипт печатает одни адреса (`hostname -I`), и они идут без имени.
fn parse_network(value: &str) -> Vec<OverviewInterface> {
    let interfaces = parse_interfaces(value);
    if !interfaces.is_empty() {
        return interfaces;
    }
    let addresses = value
        .split_whitespace()
        .map(str::to_string)
        .collect::<Vec<_>>();
    if addresses.is_empty() {
        Vec::new()
    } else {
        vec![OverviewInterface {
            name: None,
            addresses,
        }]
    }
}

/// Читает `ip -o addr`: адреса каждого интерфейса.
fn parse_interfaces(value: &str) -> Vec<OverviewInterface> {
    let mut result: Vec<OverviewInterface> = Vec::new();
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
        if let Some(item) = result
            .iter_mut()
            .find(|item| item.name.as_deref() == Some(*name))
        {
            item.addresses.push((*address).to_string());
        } else {
            result.push(OverviewInterface {
                name: Some((*name).to_string()),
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
        )
        .unwrap();
        assert_eq!(memory.total_bytes, 6_044_512 * 1024);
        assert_eq!(memory.free_bytes, 1_743_824 * 1024);
        assert_eq!(memory.used_bytes, (6_044_512 - 1_743_824) * 1024);
        assert!((memory.percent - 71.15).abs() < 0.01, "{}", memory.percent);
        let old = parse_memory(
            "MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 200 kB\nShmem: 30 kB\nSReclaimable: 20 kB\n",
        )
        .unwrap();
        assert_eq!(old.free_bytes, 340 * 1024);
    }

    /// Без общего объёма память не выдумывается: нулей вместо неизвестного нет.
    #[test]
    fn memory_that_was_not_reported_is_not_made_up() {
        assert!(parse_memory("").is_none());
        assert!(parse_memory("cat: /proc/meminfo: Permission denied\n").is_none());
        assert!(parse_memory("MemFree: 100 kB\nSwapTotal: 0 kB\n").is_none());
    }

    /// Подкачка есть, подкачки нет и сведений о подкачке нет — три разных ответа.
    #[test]
    fn swap_is_read() {
        let swap =
            parse_swap("SwapCached: 23448 kB\nSwapTotal: 1000 kB\nSwapFree: 750 kB\n").unwrap();
        assert_eq!(
            (swap.total_bytes, swap.used_bytes),
            (1000 * 1024, 250 * 1024)
        );
        assert_eq!(swap.percent, 25.0);
        let none = parse_swap("MemTotal: 5 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n").unwrap();
        assert_eq!((none.total_bytes, none.percent), (0, 0.0));
        assert!(parse_swap("MemTotal: 5 kB\n").is_none());
        assert!(parse_swap("").is_none());
    }

    /// Счётчики процессора: занятое время — всё, кроме idle и iowait.
    #[test]
    fn cpu_ticks_are_read_from_the_stat_row() {
        assert_eq!(
            parse_cpu_ticks("100 0 100 700 100 0 0 0"),
            Some(CpuTicks {
                busy: 200,
                total: 1000
            })
        );
        assert_eq!(parse_cpu_ticks(""), None);
        assert_eq!(parse_cpu_ticks("1 2 3 4"), None);
        assert_eq!(parse_cpu_ticks("1 2 x 4 5"), None);
        // Переполнение суммы — не ноль, а «неизвестно».
        assert_eq!(parse_cpu_ticks(&format!("{} 1 1 1 1", u64::MAX)), None);
    }

    /// Загрузка процессора — доля времени не в простое между двумя замерами.
    /// Без замера или без хода времени между ними загрузки нет, а не ноль.
    #[test]
    fn cpu_load_is_the_share_of_busy_time() {
        let load = parse_cpu_utilization("100 0 100 700 100 0 0 0", "150 0 110 720 120 0 0 0");
        assert_eq!(load, Some(60.0));
        assert_eq!(parse_cpu_utilization("1 2 3 4 5", "1 2 3 4 5"), None);
        assert_eq!(parse_cpu_utilization("", "1 2 3 4 5"), None);
        // Счётчики пошли назад: сервер перезагрузился между замерами.
        assert_eq!(parse_cpu_utilization("9 9 9 9 9", "1 2 3 4 5"), None);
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
        assert_eq!(interfaces[0].name.as_deref(), Some("lo"));
        assert_eq!(interfaces[0].addresses, ["127.0.0.1/8", "::1/128"]);
        assert_eq!(interfaces[1].name.as_deref(), Some("eth0"));
        assert_eq!(interfaces[1].addresses, ["172.17.0.6/16"]);
        assert!(parse_interfaces("172.17.0.6 \n").is_empty());
    }

    /// Без программы `ip` сервер называет одни адреса: они показаны без имени
    /// интерфейса, а не под выдуманным.
    #[test]
    fn addresses_without_an_interface_have_no_name() {
        assert_eq!(
            parse_network("172.17.0.6 10.0.0.2 \n"),
            [OverviewInterface {
                name: None,
                addresses: vec!["172.17.0.6".to_string(), "10.0.0.2".to_string()],
            }]
        );
        assert!(parse_network("\n").is_empty());
        assert_eq!(
            parse_network("2: eth0    inet 10.0.0.2/24 scope global eth0\n")[0]
                .name
                .as_deref(),
            Some("eth0")
        );
    }

    /// Средняя нагрузка — первые три числа `/proc/loadavg`; без них её нет.
    #[test]
    fn load_averages_are_the_first_three_numbers() {
        assert_eq!(
            parse_load_averages("0.19 0.22 0.46 11/495 21"),
            Some([0.19, 0.22, 0.46])
        );
        assert_eq!(parse_load_averages(""), None);
        assert_eq!(parse_load_averages("0.19 0.22"), None);
        assert_eq!(parse_load_averages("0.19 x 0.46"), None);
        assert_eq!(parse_load_averages("0.19 -1 0.46"), None);
        assert_eq!(parse_load_averages("NaN 0.2 0.3"), None);
    }

    /// Возможности сервера для разбора обзора.
    fn capabilities(distro: Option<&str>, architecture: Option<&str>) -> ServerCapabilities {
        let mut capabilities = crate::ssh::parse_capabilities_probe("");
        capabilities.distro = distro.map(str::to_string);
        capabilities.architecture = architecture.map(str::to_string);
        capabilities
    }

    /// Полный вывод скрипта даёт обзор со всеми сведениями.
    #[test]
    fn a_full_overview_is_put_together() {
        let output = "\n__SERVMGRBOX_OVERVIEW_V1__profile\nhostname\tweb-1\nkernel\t6.1.0-18-amd64\n\n__SERVMGRBOX_OVERVIEW_V1__memory\nMemTotal: 1000 kB\nMemAvailable: 400 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n\n__SERVMGRBOX_OVERVIEW_V1__storage\nFilesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sda1 1000 250 750 25% /\n\n__SERVMGRBOX_OVERVIEW_V1__uptime\n169330\n0.19 0.22 0.46 11/495 21\n\n__SERVMGRBOX_OVERVIEW_V1__network\n2: eth0    inet 10.0.0.2/24 scope global eth0\n\n__SERVMGRBOX_OVERVIEW_V1__cpu\nbefore\t100 0 100 700 100 0 0 0\nafter\t150 0 110 720 120 0 0 0\ncores\t4\nmodel\tAMD EPYC 7B13\n";
        let overview = parse_overview(
            "s1",
            &capabilities(Some("Debian GNU/Linux 12"), Some("x86_64")),
            output,
        );
        assert_eq!(overview.server_id, "s1");
        assert_eq!(overview.hostname.as_deref(), Some("web-1"));
        assert_eq!(overview.kernel.as_deref(), Some("6.1.0-18-amd64"));
        assert_eq!(overview.os.as_deref(), Some("Debian GNU/Linux 12"));
        assert_eq!(overview.architecture.as_deref(), Some("x86_64"));
        assert_eq!(
            overview.cpu,
            CpuOverview {
                ticks: Some(CpuTicks {
                    busy: 260,
                    total: 1100
                }),
                percent: Some(60.0),
                cores: Some(4),
                model: Some("AMD EPYC 7B13".to_string()),
            }
        );
        assert_eq!(overview.memory.unwrap().used_bytes, 600 * 1024);
        assert_eq!(overview.swap.unwrap().total_bytes, 0);
        assert_eq!(overview.disks[0].mount, "/");
        assert_eq!(overview.uptime_seconds, Some(169_330));
        assert_eq!(overview.load_averages, Some([0.19, 0.22, 0.46]));
        assert_eq!(overview.interfaces[0].name.as_deref(), Some("eth0"));
    }

    /// Сервер, который ничего не сообщил, даёт обзор без единой заглушки:
    /// ни «unknown», ни нулей на месте неизвестного.
    #[test]
    fn an_overview_of_a_silent_server_has_no_placeholders() {
        let output = "\n__SERVMGRBOX_OVERVIEW_V1__profile\nhostname\t\nkernel\t\n\n__SERVMGRBOX_OVERVIEW_V1__memory\n\n__SERVMGRBOX_OVERVIEW_V1__storage\n\n__SERVMGRBOX_OVERVIEW_V1__uptime\n\n\n\n__SERVMGRBOX_OVERVIEW_V1__network\n\n\n__SERVMGRBOX_OVERVIEW_V1__cpu\nbefore\t\nafter\t\ncores\t0\nmodel\t\n";
        for overview in [
            parse_overview("s1", &capabilities(None, None), output),
            parse_overview("s1", &capabilities(None, None), "garbage\n"),
            parse_overview("s1", &capabilities(None, None), ""),
        ] {
            assert_eq!(overview.hostname, None);
            assert_eq!(overview.kernel, None);
            assert_eq!(overview.os, None);
            assert_eq!(overview.architecture, None);
            assert_eq!(
                overview.cpu,
                CpuOverview {
                    ticks: None,
                    percent: None,
                    cores: None,
                    model: None,
                }
            );
            assert!(overview.memory.is_none() && overview.swap.is_none());
            assert!(overview.disks.is_empty() && overview.interfaces.is_empty());
            assert_eq!(overview.uptime_seconds, None);
            assert_eq!(overview.load_averages, None);
        }
    }

    /// Время работы без нагрузки и наоборот читаются независимо.
    #[test]
    fn uptime_and_load_do_not_depend_on_each_other() {
        let only_load = parse_overview(
            "s1",
            &capabilities(None, None),
            "__SERVMGRBOX_OVERVIEW_V1__uptime\n\n0.5 0.4 0.3 1/9 7\n",
        );
        assert_eq!(only_load.uptime_seconds, None);
        assert_eq!(only_load.load_averages, Some([0.5, 0.4, 0.3]));
        let only_uptime = parse_overview(
            "s1",
            &capabilities(None, None),
            "__SERVMGRBOX_OVERVIEW_V1__uptime\n42\n\n",
        );
        assert_eq!(only_uptime.uptime_seconds, Some(42));
        assert_eq!(only_uptime.load_averages, None);
    }
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::ssh::live_tests::{fw_server, systemd_server};
    use crate::sudo::live_tests::root_client;

    /// Подключение сразу сообщает, что есть на сервере, и на Alpine, и на
    /// Debian: отдельного чтения обзора для этого не нужно.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_connecting_tells_what_the_server_has() {
        let _turn = firewall_server_turn();
        let (alpine, alpine_id) = fw_server();
        let connection = super::connect(&alpine.store, &alpine_id, None).unwrap();
        assert_eq!(connection.server_id, alpine_id);
        let capabilities = connection.capabilities;
        assert!(
            capabilities
                .distro
                .as_deref()
                .is_some_and(|distro| distro.starts_with("Alpine Linux")),
            "{:?}",
            capabilities.distro
        );
        assert_eq!(capabilities.package_manager.as_deref(), Some("apk"));
        assert_eq!(
            capabilities.architecture,
            Some(sh(&mut root_client(), "uname -m"))
        );
        assert!(!capabilities.systemd);

        let (debian, debian_id, _systemd_turn) = systemd_server();
        let capabilities = super::connect(&debian.store, &debian_id, None)
            .unwrap()
            .capabilities;
        assert!(
            capabilities
                .distro
                .as_deref()
                .is_some_and(|distro| distro.starts_with("Debian")),
            "{:?}",
            capabilities.distro
        );
        assert_eq!(capabilities.package_manager.as_deref(), Some("apt-get"));
        assert!(capabilities.systemd);
        assert!(capabilities.architecture.is_some());
    }

    /// Обзор настоящего сервера приходит одним ответом, и в нём есть всё, что
    /// сервер умеет сообщить.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_overview_is_complete() {
        let _turn = firewall_server_turn();
        let (live, id) = fw_server();
        let overview = overview(&live.store, &id, None).unwrap();
        let mut root = root_client();
        assert_eq!(overview.server_id, id);
        assert_eq!(overview.hostname, Some(sh(&mut root, "hostname")));
        assert_eq!(overview.kernel, Some(sh(&mut root, "uname -r")));
        assert_eq!(overview.architecture, Some(sh(&mut root, "uname -m")));
        assert!(
            overview
                .os
                .as_deref()
                .is_some_and(|os| os.starts_with("Alpine Linux")),
            "{:?}",
            overview.os
        );
        let ticks = overview.cpu.ticks.unwrap();
        assert!(ticks.busy > 0 && ticks.busy < ticks.total);
        assert!((0.0..=100.0).contains(&overview.cpu.percent.unwrap()));
        assert!(overview.cpu.cores.unwrap() > 0);
        let memory = overview.memory.unwrap();
        assert!(memory.used_bytes > 0 && memory.used_bytes < memory.total_bytes);
        assert!(overview.swap.is_some());
        assert!(overview.disks.iter().any(|disk| disk.mount == "/"));
        assert!(overview.uptime_seconds.unwrap() > 0);
        assert!(overview.load_averages.is_some());
        assert!(overview
            .interfaces
            .iter()
            .any(|interface| interface.name.is_some() && !interface.addresses.is_empty()));

        // Счётчики процессора растут от чтения к чтению: по их разнице экран
        // считает загрузку за свой период.
        let later = super::overview(&live.store, &id, None)
            .unwrap()
            .cpu
            .ticks
            .unwrap();
        assert!(later.total > ticks.total && later.busy >= ticks.busy);

        // На Debian с GNU coreutils тот же скрипт даёт те же сведения.
        let (debian, debian_id, _systemd_turn) = systemd_server();
        let overview = super::overview(&debian.store, &debian_id, None).unwrap();
        assert!(overview.hostname.is_some() && overview.kernel.is_some());
        assert!(
            overview
                .os
                .as_deref()
                .is_some_and(|os| os.starts_with("Debian")),
            "{:?}",
            overview.os
        );
        assert!(overview.cpu.ticks.is_some() && overview.cpu.cores.is_some());
        assert!(overview.memory.is_some_and(|memory| memory.total_bytes > 0));
        assert!(overview.disks.iter().any(|disk| disk.mount == "/"));
        assert!(overview.uptime_seconds.is_some() && overview.load_averages.is_some());
        assert!(!overview.interfaces.is_empty());
    }

    /// Прежний вид обзора, карточками, пока жив старый экран.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_old_overview_has_every_card() {
        let _turn = firewall_server_turn();
        let (live, id) = fw_server();
        let cards = dashboard(&live.store, &id, None).unwrap();
        let seen: Vec<&str> = cards
            .iter()
            .map(|card| match card {
                DashboardCard::Profile { summary } => {
                    assert_eq!(summary.server_id, id);
                    assert_eq!(summary.capabilities.package_manager.as_deref(), Some("apk"));
                    "profile"
                }
                DashboardCard::Cpu { .. } => "cpu",
                DashboardCard::Memory { .. } => "memory",
                DashboardCard::Storage { .. } => "storage",
                DashboardCard::Uptime { .. } => "uptime",
                DashboardCard::Network { interfaces } => {
                    assert!(!interfaces.is_empty());
                    "network"
                }
            })
            .collect();
        assert_eq!(
            seen,
            ["profile", "cpu", "memory", "storage", "uptime", "network"]
        );
    }
}
