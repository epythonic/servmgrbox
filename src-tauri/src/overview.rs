//! Раздел «Обзор»: подключение к серверу и сводка о нём.
//!
//! Сведения собирает один скрипт, `scripts/overview.sh`; здесь разбирается его
//! вывод. Чего сервер не сообщил, то остаётся `None`: заглушек вроде «unknown»
//! и нулей вместо неизвестного здесь нет, текст для этого случая пишет
//! интерфейс на своём языке.

mod models;

pub(crate) use self::models::*;
use crate::file_systems;
use crate::file_systems::FileSystemKind;
use crate::memory_load::{parse_load_averages, MemoryTable};
use crate::script_output::{new_mark, sections};
use crate::ssh::ServerCapabilities;
use crate::ssh::{command_error, detect_capabilities, with_client};
use crate::storage::Store;
use crate::AppError;
use chrono::Utc;
use std::collections::HashMap;

/// Предел вывода [`SCRIPT`].
const OUTPUT_LIMIT: usize = 256 * 1024;
/// Сколько первых счётчиков строки `cpu` складываются в общее время. Дальше стоит
/// время гостевых систем, а оно уже посчитано в первых двух.
const CPU_COUNTERS: usize = 8;
/// Скрипт сбора сведений.
const SCRIPT: &str = include_str!("scripts/overview.sh");
/// Сколько секунд ждать одну сетевую файловую систему: обзор читается каждые пять
/// секунд, и молчащая задерживала бы его каждый раз.
const DISK_PATIENCE: u8 = 1;

/// Подключается к серверу и выясняет, что на нём есть. Ответ запоминается у
/// соединения, поэтому остальные разделы возможности заново не выясняют.
pub fn connect(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ServerConnection, AppError> {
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
/// соединение уже знает или выяснит тут же. Код выхода скрипта не важен;
/// ошибка — только если он не напечатал ни одного раздела.
pub fn overview(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ServerOverview, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        let capabilities = detect_capabilities(client)?;
        let mark = new_mark();
        let disks = file_systems::script(DISK_PATIENCE, true);
        let script = format!("mark={mark}\n{SCRIPT}\n{disks}");
        let output = client.exec_posix_survey(&script, OUTPUT_LIMIT)?;
        let parts = sections(&output.stdout, &mark);
        if parts.is_empty() {
            return Err(command_error(&output).into());
        }
        Ok(put_together(&profile.id, &capabilities, &parts))
    })
}

/// Складывает обзор из частей ответа и возможностей сервера.
fn put_together(
    server_id: &str,
    capabilities: &ServerCapabilities,
    parts: &HashMap<&str, Vec<&str>>,
) -> ServerOverview {
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let profile = fields(lines("profile"));
    let memory = MemoryTable::read(lines("memory"));
    let (uptime, load) = match lines("uptime") {
        [uptime, load, ..] => (*uptime, *load),
        [uptime] => (*uptime, ""),
        [] => ("", ""),
    };
    ServerOverview {
        server_id: server_id.to_string(),
        collected_at: Utc::now().to_rfc3339(),
        hostname: named(profile.get("hostname").copied()),
        os: capabilities.distro.clone(),
        kernel: named(profile.get("kernel").copied()),
        architecture: capabilities.architecture.clone(),
        cpu: read_cpu(&fields(lines("cpu"))),
        memory: memory.memory(),
        swap: memory.swap(),
        disks: file_systems::parse(lines("disks"))
            .into_iter()
            // Файлы в памяти видны в карточке памяти, диска они не занимают.
            .filter(|system| system.kind != FileSystemKind::Memory || system.mount == "/")
            .collect(),
        uptime_seconds: positive(uptime),
        load_averages: parse_load_averages(load),
        interfaces: parse_network(lines("network")),
    }
}

/// Процессор из двух замеров времени, числа ядер и модели.
fn read_cpu(cpu: &HashMap<&str, &str>) -> CpuOverview {
    let text = |name: &str| cpu.get(name).copied().unwrap_or_default();
    CpuOverview {
        ticks: parse_cpu_ticks(text("after")),
        percent: parse_cpu_utilization(text("before"), text("after")),
        cores: positive(text("cores")),
        model: named(cpu.get("model").copied()),
    }
}

/// Число больше нуля; ноль на его месте значит «не узнано».
fn positive<T: std::str::FromStr + PartialOrd + Default>(value: &str) -> Option<T> {
    value
        .trim()
        .parse()
        .ok()
        .filter(|number| *number > T::default())
}

/// Значение, названное сервером; пустое считается отсутствующим.
fn named(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Строки «ключ, табуляция, значение».
fn fields<'a>(lines: &[&'a str]) -> HashMap<&'a str, &'a str> {
    lines
        .iter()
        .filter_map(|line| line.split_once('\t'))
        .collect()
}

/// Счётчики времени процессора из строки `cpu` файла `/proc/stat` без её
/// первого слова. Простоем считаются четвёртое и пятое поля: idle и iowait.
/// `None`, если полей меньше пяти или среди них не число.
fn parse_cpu_ticks(row: &str) -> Option<CpuTicks> {
    let fields = row
        .split_whitespace()
        .take(CPU_COUNTERS)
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

/// Сетевые интерфейсы сервера. Вывод `ip -o addr` даёт имена; без программы
/// `ip` скрипт печатает одни адреса (`hostname -I`), и они идут без имени.
fn parse_network(lines: &[&str]) -> Vec<OverviewInterface> {
    let mut interfaces: Vec<OverviewInterface> = Vec::new();
    for (name, address) in lines.iter().filter_map(|line| interface_address(line)) {
        let known = interfaces
            .iter_mut()
            .find(|interface| interface.name.as_deref() == Some(name));
        match known {
            Some(interface) => interface.addresses.push(address.to_string()),
            None => interfaces.push(OverviewInterface {
                name: Some(name.to_string()),
                addresses: vec![address.to_string()],
            }),
        }
    }
    if interfaces.is_empty() {
        let addresses: Vec<String> = lines
            .iter()
            .flat_map(|line| line.split_whitespace())
            .map(str::to_string)
            .collect();
        if !addresses.is_empty() {
            interfaces.push(OverviewInterface {
                name: None,
                addresses,
            });
        }
    }
    interfaces
}

/// Интерфейс и адрес из строки `ip -o addr`: номер, имя, семейство, адрес.
fn interface_address(line: &str) -> Option<(&str, &str)> {
    let mut words = line.split_whitespace().skip(1);
    let (name, family, address) = (words.next()?, words.next()?, words.next()?);
    matches!(family, "inet" | "inet6").then_some((name, address))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // Время гостевых систем (два последних поля) уже есть в первых двух.
        assert_eq!(
            parse_cpu_ticks("100 0 100 700 100 0 0 0 90 0"),
            parse_cpu_ticks("100 0 100 700 100 0 0 0")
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

    /// Интерфейсы из вывода `ip -o addr` или `hostname -I`.
    fn network(text: &str) -> Vec<OverviewInterface> {
        parse_network(&text.lines().collect::<Vec<_>>())
    }

    /// Адреса одного интерфейса собираются вместе; в выводе `hostname -I`
    /// интерфейсов нет.
    #[test]
    fn interfaces_collect_their_addresses() {
        let interfaces = network(
            "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever preferred_lft forever\n1: lo    inet6 ::1/128 scope host \\       valid_lft forever preferred_lft forever\n11: eth0    inet 172.17.0.6/16 brd 172.17.255.255 scope global eth0\\       valid_lft forever preferred_lft forever\n",
        );
        assert_eq!(interfaces.len(), 2);
        assert_eq!(interfaces[0].name.as_deref(), Some("lo"));
        assert_eq!(interfaces[0].addresses, ["127.0.0.1/8", "::1/128"]);
        assert_eq!(interfaces[1].name.as_deref(), Some("eth0"));
        assert_eq!(interfaces[1].addresses, ["172.17.0.6/16"]);
        assert_eq!(network("172.17.0.6 \n")[0].name, None);
    }

    /// Без программы `ip` сервер называет одни адреса: они показаны без имени
    /// интерфейса, а не под выдуманным.
    #[test]
    fn addresses_without_an_interface_have_no_name() {
        assert_eq!(
            network("172.17.0.6 10.0.0.2 \n"),
            [OverviewInterface {
                name: None,
                addresses: vec!["172.17.0.6".to_string(), "10.0.0.2".to_string()],
            }]
        );
        assert!(network("\n").is_empty());
        assert_eq!(
            network("2: eth0    inet 10.0.0.2/24 scope global eth0\n")[0]
                .name
                .as_deref(),
            Some("eth0")
        );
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
        let output = "\nM profile\nhostname\tweb-1\nkernel\t6.1.0-18-amd64\n\nM memory\nMemTotal: 1000 kB\nMemAvailable: 400 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n\nM disks\nmount\t8:1\text4\t/dev/sda1\t/\t/\t\nmount\t0:9\ttmpfs\ttmpfs\t/\t/run\t\nspace\t8:1\t1000\t250\t750\nspace\t0:9\t10\t10\t0\n\nM uptime\n169330\n0.19 0.22 0.46 11/495 21\n\nM network\n2: eth0    inet 10.0.0.2/24 scope global eth0\n\nM cpu\nbefore\t100 0 100 700 100 0 0 0\nafter\t150 0 110 720 120 0 0 0\ncores\t4\nmodel\tAMD EPYC 7B13\n";
        let overview = put_together(
            "s1",
            &capabilities(Some("Debian GNU/Linux 12"), Some("x86_64")),
            &sections(output, "M"),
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
        assert_eq!(overview.disks.len(), 1);
        assert_eq!(overview.disks[0].mount, "/");
        assert_eq!(overview.disks[0].space.as_ref().unwrap().percent, 25.0);
        assert_eq!(overview.uptime_seconds, Some(169_330));
        assert_eq!(overview.load_averages, Some([0.19, 0.22, 0.46]));
        assert_eq!(overview.interfaces[0].name.as_deref(), Some("eth0"));
    }

    /// Ответ Alpine с программой `ip`: занятая память, загрузка и адрес вместе с
    /// именем интерфейса.
    const ALPINE: &str = "\nM profile\nhostname\tcf5294ee71b7\nkernel\t7.0.14-linuxkit\n\nM memory\nMemTotal:        6044512 kB\nMemFree:          397316 kB\nMemAvailable:    1743824 kB\nBuffers:          135576 kB\nCached:          1175656 kB\nSwapCached:        23448 kB\nShmem:            147488 kB\nSReclaimable:     378096 kB\nSwapTotal:       1048572 kB\nSwapFree:         262143 kB\nHugePages_Total:       0\nHugepagesize:       2048 kB\n\nM uptime\n166966\n0.00 0.07 0.22 4/486 80476\n\nM network\n11: eth0    inet 172.17.0.9/16 brd 172.17.255.255 scope global eth0\\       valid_lft forever preferred_lft forever\n11: eth0    inet6 fd00::9/64 scope global \\       valid_lft forever preferred_lft forever\n12: tun0    inet 10.8.0.1 peer 10.8.0.2/32 scope global tun0\\       valid_lft forever preferred_lft forever\n\nM cpu\nbefore\t4336771 161 2085815 59566183 283014 0 652779 0\nafter\t4336781 161 2085825 59566263 283014 0 652779 0\n\ncores\t4\nmodel\tIntel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz\nM disks\nmount\t254:1\text4\t/dev/vda1\t/\t/\t\nspace\t254:1\t1000\t250\t750\n";
    /// Ответ Debian без программы `ip` и без модели процессора.
    const DEBIAN: &str = "\nM profile\nhostname\t4e83f6af8e24\nkernel\t6.1.0-18-arm64\n\nM memory\nMemTotal:        2000000 kB\nMemFree:          500000 kB\nMemAvailable:    1500000 kB\nSwapTotal:             0 kB\nSwapFree:              0 kB\n\nM uptime\n59\n1.50 0.75 0.25 14/506 149344\n\nM network\n172.17.0.2 fd00::2 \n\nM cpu\nbefore\t4336771 161 2085814 59566183 283014 0 652779 0\nafter\t4336771 161 2085814 59566283 283014 0 652779 0\n\ncores\t2\nmodel\t\nM disks\n";

    /// Разбирает ответ, в котором части отмечены буквой `M`.
    fn read(output: &str) -> ServerOverview {
        put_together("s1", &capabilities(None, None), &sections(output, "M"))
    }

    /// Настоящие ответы Alpine и Debian читаются до последнего числа.
    #[test]
    fn real_answers_are_read() {
        let alpine = read(ALPINE);
        assert_eq!(alpine.hostname.as_deref(), Some("cf5294ee71b7"));
        assert_eq!(alpine.kernel.as_deref(), Some("7.0.14-linuxkit"));
        let memory = alpine.memory.unwrap();
        assert_eq!(
            (memory.total_bytes, memory.free_bytes, memory.used_bytes),
            (6_189_580_288, 1_785_675_776, 4_403_904_512)
        );
        let swap = alpine.swap.unwrap();
        assert_eq!((swap.total_bytes, swap.percent), (1_073_737_728, 75.0));
        assert_eq!(alpine.uptime_seconds, Some(166_966));
        assert_eq!(alpine.load_averages, Some([0.0, 0.07, 0.22]));
        let named = |name: &str, addresses: &[&str]| OverviewInterface {
            name: Some(name.to_string()),
            addresses: addresses.iter().map(ToString::to_string).collect(),
        };
        assert_eq!(
            alpine.interfaces,
            [
                named("eth0", &["172.17.0.9/16", "fd00::9/64"]),
                named("tun0", &["10.8.0.1"]),
            ]
        );
        assert_eq!(
            alpine.cpu,
            CpuOverview {
                ticks: Some(CpuTicks {
                    busy: 7_075_546,
                    total: 66_924_823
                }),
                percent: Some(20.0),
                cores: Some(4),
                model: Some("Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz".to_string()),
            }
        );
        assert_eq!(alpine.disks.len(), 1);

        let debian = read(DEBIAN);
        assert_eq!(debian.memory.unwrap().percent, 25.0);
        assert_eq!(debian.swap.unwrap().total_bytes, 0);
        assert_eq!(debian.uptime_seconds, Some(59));
        assert_eq!(debian.load_averages, Some([1.5, 0.75, 0.25]));
        assert_eq!(debian.interfaces.len(), 1);
        assert_eq!(debian.interfaces[0].name, None);
        assert_eq!(debian.interfaces[0].addresses, ["172.17.0.2", "fd00::2"]);
        assert_eq!(debian.cpu.percent, Some(0.0));
        assert_eq!((debian.cpu.cores, debian.cpu.model), (Some(2), None));
        assert!(debian.disks.is_empty());
    }

    /// Сервер, который ничего не сообщил, даёт обзор без единой заглушки:
    /// ни «unknown», ни нулей на месте неизвестного.
    #[test]
    fn an_overview_of_a_silent_server_has_no_placeholders() {
        let output = "\nM profile\nhostname\t\nkernel\t\n\nM memory\n\nM disks\n\nM uptime\n\n\n\nM network\n\n\nM cpu\nbefore\t\nafter\t\ncores\t0\nmodel\t\n";
        for overview in [read(output), read("garbage\n"), read("")] {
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
        let only_load = read("M uptime\n\n0.5 0.4 0.3 1/9 7\n");
        assert_eq!(only_load.uptime_seconds, None);
        assert_eq!(only_load.load_averages, Some([0.5, 0.4, 0.3]));
        let only_uptime = read("M uptime\n42\n\n");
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
}
