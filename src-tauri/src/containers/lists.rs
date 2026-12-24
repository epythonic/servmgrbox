//! Списки контейнеров, образов, томов и сетей и нагрузка контейнеров.

use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::container_runtime::{self, find};
use crate::models::*;
use crate::script_output::{new_mark, sections};
use crate::ssh::{with_client, ContainerRuntime, SshClient, COMMAND_TIMEOUT};
use crate::storage::Store;
use chrono::DateTime;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Скрипт, который читает список одного вида ресурсов.
const ITEMS_SCRIPT: &str = include_str!("../scripts/container_items.sh");
/// Предел вывода скрипта. Состояние одного контейнера занимает до 20 КБ: в нём
/// лежит журнал проверок здоровья.
const ITEMS_LIMIT_BYTES: usize = 16 * 1024 * 1024;
/// Сколько байт из этого предела отдано состояниям; остальное — записям списка.
/// Что не поместилось, скрипт не печатает и говорит об этом.
const STATES_LIMIT_BYTES: usize = 13 * 1024 * 1024;
/// Предел вывода нагрузки.
const LOAD_LIMIT_BYTES: usize = 1024 * 1024;
/// Сколько записей уходит в интерфейс; сверх этого список помечен неполным.
const ITEM_LIMIT: usize = 2000;
/// Сети, которые программа создаёт сама и удалить не даёт.
const BUILTIN_NETWORKS: [&str; 4] = ["bridge", "host", "none", "podman"];

/// Среда контейнеров сервера; её отсутствие — отказ `Unavailable`.
pub(super) fn runtime_of(client: &mut SshClient) -> Result<ContainerRuntime, String> {
    find(client)?.map_err(|detail| {
        ContainerFailure {
            detail,
            ..ContainerFailure::new(ContainerReason::Unavailable, "")
        }
        .into_error()
    })
}

/// Читает записи одного раздела. `only` оставляет один контейнер: по имени
/// или полному идентификатору.
fn read_items(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    section: &str,
    only: &str,
) -> Result<(String, String), String> {
    let mark = new_mark();
    let limit = (ITEM_LIMIT + 1).to_string();
    let room = STATES_LIMIT_BYTES.to_string();
    let output = container_runtime::run_script(
        client,
        profile,
        store,
        runtime,
        ITEMS_SCRIPT,
        &[&runtime.program, &mark, section, &limit, &room, only],
        ITEMS_LIMIT_BYTES,
    )?;
    if !sections(&output, &mark).contains_key("end") {
        return Err("The container runtime returned an incomplete resource response".to_string());
    }
    Ok((output, mark))
}

/// Читает раздел целиком и разбирает его записи.
fn list<T>(
    store: &Store,
    server_id: &str,
    section: &str,
    parse: impl Fn(&HashMap<&str, Vec<&str>>) -> Vec<T>,
    operation_id: Option<&str>,
) -> Result<ResourceList<T>, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = runtime_of(client)?;
        let (output, mark) = read_items(client, profile, store, &runtime, section, "")?;
        let parts = sections(&output, &mark);
        let mut items = parse(&parts);
        let truncated = items.len() > ITEM_LIMIT || parts.contains_key("cut");
        items.truncate(ITEM_LIMIT);
        Ok(ResourceList {
            runtime: runtime.program,
            items,
            truncated,
        })
    })
}

/// Все контейнеры сервера с их состоянием, без нагрузки.
pub fn list_containers(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ResourceList<Container>, String> {
    list(
        store,
        server_id,
        "containers",
        parse_containers,
        operation_id,
    )
}

/// Все образы: запись на каждую метку.
pub fn list_images(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ResourceList<ContainerImage>, String> {
    list(store, server_id, "images", parse_images, operation_id)
}

/// Все тома с отметкой, пользуется ли ими кто-нибудь.
pub fn list_volumes(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ResourceList<ContainerVolume>, String> {
    list(store, server_id, "volumes", parse_volumes, operation_id)
}

/// Все сети.
pub fn list_networks(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ResourceList<ContainerNetwork>, String> {
    list(store, server_id, "networks", parse_networks, operation_id)
}

/// Имена всех ресурсов этого вида: по ним узнают, занято ли имя и есть ли ещё
/// ресурс. У образа это `имя:метка` и идентификатор.
pub(super) fn names(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    kind: ResourceKind,
) -> Result<HashSet<String>, String> {
    let section = match kind {
        ResourceKind::Container => "containers",
        ResourceKind::Image => "images",
        ResourceKind::Volume => "volumes",
        ResourceKind::Network => "networks",
    };
    let (output, mark) = read_items(client, profile, store, runtime, section, "")?;
    let parts = sections(&output, &mark);
    Ok(match kind {
        ResourceKind::Container => parse_containers(&parts)
            .into_iter()
            .flat_map(|item| [item.id, item.name])
            .collect(),
        ResourceKind::Image => parse_images(&parts)
            .into_iter()
            .flat_map(|item| {
                let named = item
                    .repository
                    .zip(item.tag)
                    .map(|(name, tag)| format!("{name}:{tag}"));
                [Some(item.id), named].into_iter().flatten()
            })
            .collect(),
        ResourceKind::Volume => parse_volumes(&parts)
            .into_iter()
            .map(|item| item.name)
            .collect(),
        ResourceKind::Network => parse_networks(&parts)
            .into_iter()
            .map(|item| item.name)
            .collect(),
    })
}

/// Контейнер по имени или полному идентификатору; `None` — его нет.
pub(super) fn container_on(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    target: &str,
) -> Result<Option<Container>, String> {
    let (output, mark) = read_items(client, profile, store, runtime, "containers", target)?;
    Ok(parse_containers(&sections(&output, &mark))
        .into_iter()
        .next())
}

/// Нагрузка работающих контейнеров. Программа измеряет её около двух секунд,
/// поэтому она читается отдельно от списка. Если сообщить её программа не
/// может, список пуст и ошибки нет.
pub fn read_load(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<ContainerLoad>, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = runtime_of(client)?;
        let command = format!(
            "{} stats --no-stream --format '{{\"ID\":{{{{json .ID}}}},\"CPUPerc\":{{{{json .CPUPerc}}}},\"MemUsage\":{{{{json .MemUsage}}}},\"MemPerc\":{{{{json .MemPerc}}}}}}'",
            runtime.program
        );
        let output = container_runtime::run(
            client,
            profile,
            store,
            &runtime,
            &command,
            Some(LOAD_LIMIT_BYTES),
            COMMAND_TIMEOUT,
        )?;
        Ok(if output.exit_code == 0 {
            parse_load(&output.stdout)
        } else {
            Vec::new()
        })
    })
}

/// Строки JSON одной части; строки, которые не JSON, пропускаются.
fn records(parts: &HashMap<&str, Vec<&str>>, name: &str) -> Vec<Value> {
    parts
        .get(name)
        .into_iter()
        .flatten()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// Непустой текст поля. `<none>` и `N/A` программа пишет, когда сказать нечего.
fn reported(value: &Value, key: &str) -> Option<String> {
    let text = json_text(value, key);
    (!matches!(text.as_str(), "" | "<none>" | "N/A")).then_some(text)
}

/// Время в секундах Unix. Год 1 и раньше значит «этого ещё не было».
fn moment(text: &str) -> Option<i64> {
    let seconds = DateTime::parse_from_rfc3339(text).ok()?.timestamp();
    (seconds > 0).then_some(seconds)
}

/// Время в записи списка образов: `2026-12-16 01:13:42 +0000 UTC`.
fn listed_moment(text: &str) -> Option<i64> {
    let mut words = text.split_whitespace();
    let (date, time, zone) = (words.next()?, words.next()?, words.next()?);
    DateTime::parse_from_str(&format!("{date} {time} {zone}"), "%Y-%m-%d %H:%M:%S%.f %z")
        .ok()
        .map(|moment| moment.timestamp())
}

/// Состояние по слову Docker или Podman.
fn container_state(word: &str) -> ContainerState {
    match word {
        "running" => ContainerState::Running,
        "restarting" => ContainerState::Restarting,
        "paused" => ContainerState::Paused,
        "exited" | "stopped" => ContainerState::Exited,
        "created" | "configured" | "initialized" => ContainerState::Created,
        "removing" | "stopping" => ContainerState::Removing,
        "dead" => ContainerState::Dead,
        _ => ContainerState::Other,
    }
}

/// Итог проверки здоровья. Podman 3 и 4 называют поле `Healthcheck`, а у
/// контейнера без проверки пишут пустую строку.
fn health(state: &Value) -> Option<ContainerHealth> {
    let report = state.get("Health").or_else(|| state.get("Healthcheck"))?;
    match report.get("Status")?.as_str()? {
        "healthy" => Some(ContainerHealth::Healthy),
        "unhealthy" => Some(ContainerHealth::Unhealthy),
        "starting" => Some(ContainerHealth::Starting),
        _ => None,
    }
}

/// Контейнеры из частей `items`, `states` и `now`. Контейнер, который исчез
/// между двумя чтениями, пропущен.
fn parse_containers(parts: &HashMap<&str, Vec<&str>>) -> Vec<Container> {
    let now = parts
        .get("now")
        .and_then(|lines| lines.first()?.parse::<i64>().ok());
    let states = records(parts, "states")
        .into_iter()
        .map(|value| (json_text(&value, "ID"), value))
        .collect::<HashMap<_, _>>();
    records(parts, "items")
        .iter()
        .filter_map(|item| {
            let id = json_text(item, "ID");
            let details = states.get(&id)?;
            let state = details.get("State")?;
            let word = json_text(state, "Status");
            let kind = container_state(&word);
            let ended = matches!(
                kind,
                ContainerState::Exited | ContainerState::Dead | ContainerState::Restarting
            );
            let started_at = moment(&json_text(state, "StartedAt"));
            let exit_code = state
                .get("ExitCode")
                .and_then(Value::as_i64)
                .filter(|_| ended)
                .and_then(|code| i32::try_from(code).ok());
            // Пометка о памяти остаётся и у того, кто потерял один из своих
            // процессов, но доработал до конца: это не сбой.
            let out_of_memory =
                exit_code.is_some_and(|code| code != 0) && state["OOMKilled"] == Value::Bool(true);
            Some(Container {
                name: own_name(&json_text(item, "Names")),
                image: json_text(item, "Image"),
                state: kind,
                state_raw: (kind == ContainerState::Other).then_some(word),
                health: health(state),
                started_at,
                running_seconds: started_at
                    .zip(now)
                    .filter(|_| kind == ContainerState::Running)
                    .map(|(started, now)| (now - started).max(0)),
                finished_at: moment(&json_text(state, "FinishedAt")),
                exit_code,
                out_of_memory,
                ports: json_text(item, "Ports")
                    .split(", ")
                    .filter(|port| !port.is_empty())
                    .map(str::to_string)
                    .collect(),
                restart_policy: reported(details, "Restart").filter(|policy| policy != "no"),
                project: reported(details, "Project"),
                id,
            })
        })
        .collect()
}

/// Собственное имя контейнера. Старый Docker перечисляет рядом имена, под
/// которыми его видят связанные контейнеры: в них есть косая черта.
fn own_name(names: &str) -> String {
    names
        .split(',')
        .find(|name| !name.contains('/'))
        .unwrap_or(names)
        .to_string()
}

/// Образы из части `items`.
fn parse_images(parts: &HashMap<&str, Vec<&str>>) -> Vec<ContainerImage> {
    records(parts, "items")
        .iter()
        .map(|item| ContainerImage {
            id: json_text(item, "ID"),
            repository: reported(item, "Repository"),
            tag: reported(item, "Tag"),
            size_bytes: parse_human_size(&json_text(item, "Size")),
            created_at: listed_moment(&json_text(item, "CreatedAt")),
        })
        .collect()
}

/// Тома из частей `items` и `unused`. Второй нет, если программа не ответила,
/// какие тома свободны.
fn parse_volumes(parts: &HashMap<&str, Vec<&str>>) -> Vec<ContainerVolume> {
    let unused = parts
        .get("unused")
        .map(|names| names.iter().copied().collect::<HashSet<_>>());
    records(parts, "items")
        .iter()
        .map(|item| {
            let name = json_text(item, "Name");
            ContainerVolume {
                driver: reported(item, "Driver"),
                mountpoint: reported(item, "Mountpoint"),
                in_use: unused.as_ref().map(|names| !names.contains(name.as_str())),
                name,
            }
        })
        .collect()
}

/// Сети из части `items`.
fn parse_networks(parts: &HashMap<&str, Vec<&str>>) -> Vec<ContainerNetwork> {
    records(parts, "items")
        .iter()
        .map(|item| {
            let name = json_text(item, "Name");
            ContainerNetwork {
                id: json_text(item, "ID"),
                // Драйвер сети `none` называется словом `null`.
                driver: reported(item, "Driver").filter(|driver| driver != "null"),
                scope: reported(item, "Scope"),
                builtin: BUILTIN_NETWORKS.contains(&name.as_str()),
                name,
            }
        })
        .collect()
}

/// Нагрузка из строк JSON.
fn parse_load(output: &str) -> Vec<ContainerLoad> {
    output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|item| {
            let (memory_usage_bytes, memory_limit_bytes) =
                parse_pair_sizes(&json_text(&item, "MemUsage"));
            ContainerLoad {
                id: json_text(&item, "ID"),
                cpu_percent: parse_percent(&json_text(&item, "CPUPerc")),
                memory_percent: parse_percent(&json_text(&item, "MemPerc")),
                memory_usage_bytes,
                memory_limit_bytes,
            }
        })
        .collect()
}

/// Строковое поле; пустая строка, если его нет.
pub(super) fn json_text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Число из записи вида `1.5%`.
pub(super) fn parse_percent(value: &str) -> Option<f64> {
    value.trim().trim_end_matches('%').parse().ok()
}

/// Два размера из записи вида `1.2MB / 3GB`.
pub(super) fn parse_pair_sizes(value: &str) -> (Option<u64>, Option<u64>) {
    let values: Vec<Option<u64>> = value.split('/').take(2).map(parse_human_size).collect();
    (
        values.first().copied().flatten(),
        values.get(1).copied().flatten(),
    )
}

/// Размер в байтах из записи с двоичной или десятичной приставкой.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Вывод `container_items.sh` на Docker 29, сокращённый.
    const CONTAINERS: &str = r#"M items
{"ID":"aa","Names":"web","Image":"nginx:1","Ports":"0.0.0.0:80-\u003e80/tcp, [::]:80-\u003e80/tcp"}
{"ID":"bb","Names":"db/link,job","Image":"job","Ports":""}
{"ID":"cc","Names":"loop","Image":"loop","Ports":""}
{"ID":"dd","Names":"gone","Image":"gone","Ports":""}
{"ID":"ee","Names":"odd","Image":"odd","Ports":""}
M states
{"ID":"aa","State":{"Status":"running","OOMKilled":true,"ExitCode":0,"StartedAt":"2026-12-24T12:22:18.597011792Z","FinishedAt":"0001-01-01T00:00:00Z","Health":{"Status":"unhealthy"}},"Restart":"unless-stopped","Project":"shop"}
{"ID":"bb","State":{"Status":"exited","OOMKilled":true,"ExitCode":7,"StartedAt":"2026-12-24T12:22:18Z","FinishedAt":"2026-12-24T15:22:19.5+03:00"},"Restart":"no","Project":""}
{"ID":"cc","State":{"Status":"restarting","ExitCode":3},"Restart":"always","Project":null}
{"ID":"ee","State":{"Status":"hibernating","Healthcheck":{"Status":""}},"Restart":"","Project":""}
M now
1798114998
M end
"#;

    /// Состояние, время, код и проект читаются из двух частей; исчезнувший
    /// контейнер пропущен, незнакомое слово остаётся словом.
    #[test]
    fn containers_are_read_with_their_state() {
        let items = parse_containers(&sections(CONTAINERS, "M"));
        let names = items.iter().map(|item| item.name.as_str());
        assert_eq!(names.collect::<Vec<_>>(), ["web", "job", "loop", "odd"]);
        let web = &items[0];
        assert_eq!(
            (web.state, web.health, web.exit_code),
            (
                ContainerState::Running,
                Some(ContainerHealth::Unhealthy),
                None
            )
        );
        assert_eq!(
            (web.started_at, web.finished_at),
            (Some(1_798_114_938), None)
        );
        assert_eq!(web.ports, ["0.0.0.0:80->80/tcp", "[::]:80->80/tcp"]);
        assert_eq!(web.restart_policy.as_deref(), Some("unless-stopped"));
        assert_eq!(web.project.as_deref(), Some("shop"));
        let job = &items[1];
        assert_eq!(
            (job.state, job.exit_code),
            (ContainerState::Exited, Some(7))
        );
        assert_eq!(job.finished_at, Some(1_798_114_939));
        assert_eq!(
            (job.health, &job.restart_policy, &job.project),
            (None, &None, &None)
        );
        assert_eq!(
            (items[2].state, items[2].exit_code),
            (ContainerState::Restarting, Some(3))
        );
        // Время работы — по часам сервера; память виновата, только если сбой был.
        assert_eq!((web.running_seconds, web.out_of_memory), (Some(60), false));
        assert_eq!((job.running_seconds, job.out_of_memory), (None, true));
        assert!(!items[2].out_of_memory);
        assert_eq!(items[3].state_raw.as_deref(), Some("hibernating"));
        assert_eq!(items[3].health, None);
    }

    /// Без часов сервера время работы не выдумывается, а от спешащих оно не
    /// становится отрицательным.
    #[test]
    fn the_running_time_needs_the_clock_of_the_server() {
        let silent = CONTAINERS.replace("M now\n1798114998\n", "");
        let ahead = CONTAINERS.replace("1798114998", "1");
        for (text, seconds) in [(silent, None), (ahead, Some(0))] {
            let items = parse_containers(&sections(&text, "M"));
            assert_eq!(items[0].running_seconds, seconds);
        }
    }

    /// Слова Podman значат то же, что слова Docker.
    #[test]
    fn the_words_of_podman_are_understood() {
        for (word, state) in [
            ("stopped", ContainerState::Exited),
            ("configured", ContainerState::Created),
            ("stopping", ContainerState::Removing),
            ("dead", ContainerState::Dead),
        ] {
            assert_eq!(container_state(word), state, "{word}");
        }
    }

    /// Безымянный образ, размер и время в записях Docker и Podman.
    #[test]
    fn images_are_read() {
        let output = "M items\n{\"ID\":\"a\",\"Repository\":\"alpine\",\"Tag\":\"3\",\"Size\":\"13.6MB\",\"CreatedAt\":\"2026-12-16 01:13:42 +0000 UTC\"}\n{\"ID\":\"b\",\"Repository\":\"\\u003cnone\\u003e\",\"Tag\":\"\\u003cnone\\u003e\",\"Size\":\"1.85 MB\",\"CreatedAt\":\"2026-12-24 15:14:34.25 +0300 MSK\"}\nnot json\nM end\n";
        let images = parse_images(&sections(output, "M"));
        assert_eq!(images.len(), 2);
        assert_eq!(
            (images[0].repository.as_deref(), images[0].tag.as_deref()),
            (Some("alpine"), Some("3"))
        );
        assert_eq!(
            (images[0].size_bytes, images[0].created_at),
            (Some(13_600_000), Some(1_797_383_622))
        );
        assert_eq!((&images[1].repository, &images[1].tag), (&None, &None));
        assert_eq!(
            (images[1].size_bytes, images[1].created_at),
            (Some(1_850_000), Some(1_798_114_474))
        );
    }

    /// Том, которым никто не пользуется, и встроенные сети отмечены.
    #[test]
    fn volumes_and_networks_are_marked() {
        let output = "M items\n{\"Name\":\"db\",\"Driver\":\"local\",\"Mountpoint\":\"/v/db\"}\n{\"Name\":\"old\",\"Driver\":\"local\",\"Mountpoint\":\"\"}\nM unused\nold\nM end\n";
        let volumes = parse_volumes(&sections(output, "M"));
        assert_eq!(
            volumes
                .iter()
                .map(|item| (item.name.as_str(), item.in_use))
                .collect::<Vec<_>>(),
            [("db", Some(true)), ("old", Some(false))]
        );
        // Программа не сказала, какие тома свободны: занятыми они не считаются.
        let silent = parse_volumes(&sections(&output.replace("M unused\nold\n", ""), "M"));
        assert!(silent.iter().all(|item| item.in_use.is_none()));
        assert_eq!(volumes[0].mountpoint.as_deref(), Some("/v/db"));
        assert_eq!(volumes[1].mountpoint, None);
        let output = "M items\n{\"ID\":\"1\",\"Name\":\"none\",\"Driver\":\"null\",\"Scope\":\"local\"}\n{\"ID\":\"2\",\"Name\":\"shop\"}\nM end\n";
        let networks = parse_networks(&sections(output, "M"));
        assert_eq!((networks[0].builtin, &networks[0].driver), (true, &None));
        assert_eq!((networks[1].builtin, &networks[1].scope), (false, &None));
    }

    /// Нагрузка Docker; чего программа не посчитала, того нет.
    #[test]
    fn the_load_is_read() {
        let load = parse_load("{\"ID\":\"093d\",\"CPUPerc\":\"1.50%\",\"MemUsage\":\"13.5MiB / 5.764GiB\",\"MemPerc\":\"0.23%\"}\nwarning\n{\"ID\":\"b1\",\"CPUPerc\":\"--\",\"MemUsage\":\"-- / --\",\"MemPerc\":\"--\"}\n");
        assert_eq!(
            load[0],
            ContainerLoad {
                id: "093d".to_string(),
                cpu_percent: Some(1.5),
                memory_percent: Some(0.23),
                memory_usage_bytes: Some(14_155_776),
                memory_limit_bytes: Some(6_189_047_873),
            }
        );
        assert_eq!(
            (load[1].cpu_percent, load[1].memory_usage_bytes),
            (None, None)
        );
    }

    /// Размеры с двоичными и десятичными приставками.
    #[test]
    fn sizes_are_read_with_their_units() {
        for (text, bytes) in [
            ("0B", 0),
            ("512", 512),
            ("1.5kB", 1500),
            ("2KiB", 2048),
            ("1 MB", 1_000_000),
            ("1GiB", 1_073_741_824),
        ] {
            assert_eq!(parse_human_size(text), Some(bytes), "{text}");
        }
        assert_eq!(parse_human_size("--"), None);
        assert_eq!(parse_pair_sizes("1kB / --"), (Some(1000), None));
        assert_eq!(parse_pair_sizes(""), (None, None));
    }
}
