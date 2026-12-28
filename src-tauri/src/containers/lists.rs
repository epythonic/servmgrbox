//! Списки контейнеров, образов, томов и сетей и нагрузка контейнеров.

use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::container_items::Container;
use crate::container_items::{
    json_text, parse_containers, read_items, records, reported, ITEM_LIMIT,
};
use crate::container_runtime::{self, find};
use crate::containers::{
    ContainerImage, ContainerLoad, ContainerNetwork, ContainerVolume, ResourceKind, ResourceList,
};
use crate::models::ServerProfile;
use crate::ssh::{with_client, ContainerRuntime, SshClient, COMMAND_TIMEOUT};
use crate::storage::Store;
use crate::AppError;
use chrono::DateTime;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Предел вывода нагрузки.
const LOAD_LIMIT_BYTES: usize = 1024 * 1024;
/// Сети, которые программа создаёт сама и удалить не даёт.
const BUILTIN_NETWORKS: [&str; 4] = ["bridge", "host", "none", "podman"];

/// Среда контейнеров сервера; её отсутствие — отказ `Unavailable`.
pub(super) fn runtime_of(client: &mut SshClient) -> Result<ContainerRuntime, AppError> {
    find(client)?.map_err(|detail| {
        ContainerFailure {
            detail,
            ..ContainerFailure::new(ContainerReason::Unavailable, "")
        }
        .into()
    })
}

/// Читает раздел целиком и разбирает его записи.
fn list<T>(
    store: &Store,
    server_id: &str,
    section: &str,
    parse: impl Fn(&HashMap<&str, Vec<&str>>) -> Vec<T>,
    operation_id: Option<&str>,
) -> Result<ResourceList<T>, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = runtime_of(client)?;
        let answer = read_items(client, profile, store, &runtime, section, "")?;
        let parts = answer.parts();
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
) -> Result<ResourceList<Container>, AppError> {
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
) -> Result<ResourceList<ContainerImage>, AppError> {
    list(store, server_id, "images", parse_images, operation_id)
}

/// Все тома с отметкой, пользуется ли ими кто-нибудь.
pub fn list_volumes(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ResourceList<ContainerVolume>, AppError> {
    list(store, server_id, "volumes", parse_volumes, operation_id)
}

/// Все сети.
pub fn list_networks(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ResourceList<ContainerNetwork>, AppError> {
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
) -> Result<HashSet<String>, AppError> {
    let section = match kind {
        ResourceKind::Container => "containers",
        ResourceKind::Image => "images",
        ResourceKind::Volume => "volumes",
        ResourceKind::Network => "networks",
    };
    let answer = read_items(client, profile, store, runtime, section, "")?;
    let parts = answer.parts();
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

/// Нагрузка работающих контейнеров. Программа измеряет её около двух секунд,
/// поэтому она читается отдельно от списка. Если сообщить её программа не
/// может, список пуст и ошибки нет.
pub fn read_load(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<ContainerLoad>, AppError> {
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

/// Время в записи списка образов: `2026-12-16 01:13:42 +0000 UTC`.
fn listed_moment(text: &str) -> Option<i64> {
    let mut words = text.split_whitespace();
    let (date, time, zone) = (words.next()?, words.next()?, words.next()?);
    DateTime::parse_from_str(&format!("{date} {time} {zone}"), "%Y-%m-%d %H:%M:%S%.f %z")
        .ok()
        .map(|moment| moment.timestamp())
}

/// Образы из части `items`.
fn parse_images(parts: &HashMap<&str, Vec<&str>>) -> Vec<ContainerImage> {
    records(parts, "items")
        .iter()
        .map(|item| ContainerImage {
            id: json_text(item, "ID"),
            repository: reported(item, "Repository"),
            tag: reported(item, "Tag"),
            size_bytes: parse_size(&json_text(item, "Size")),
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

/// Число из записи вида `1.5%`.
pub(super) fn parse_percent(value: &str) -> Option<f64> {
    value.trim().trim_end_matches('%').parse().ok()
}

/// Два размера из записи вида `1.2MB / 3GB`.
pub(super) fn parse_pair_sizes(value: &str) -> (Option<u64>, Option<u64>) {
    let (first, second) = value.split_once('/').unwrap_or((value, ""));
    (parse_size(first), parse_size(second))
}

/// Размер в байтах из записи программы: число и единица, у Podman через пробел.
/// `KiB` считается по 1024, `kB` — по 1000. `None`, если это не размер.
fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let end = text
        .find(|sign: char| !sign.is_ascii_digit() && sign != '.')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let unit = unit.trim_start().to_ascii_lowercase();
    let prefix = match unit.as_str() {
        "" => "",
        _ => unit.strip_suffix('b')?,
    };
    let (prefix, step) = match prefix.strip_suffix('i') {
        Some(prefix) => (prefix, 1024_f64),
        None => (prefix, 1000_f64),
    };
    let power = ["", "k", "m", "g", "t", "p"]
        .iter()
        .position(|known| *known == prefix)?;
    let bytes = number.parse::<f64>().ok()? * step.powi(power as i32);
    Some(bytes as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script_output::sections;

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
            // Так пишут Docker (без пробела) и Podman (с пробелом).
            ("13.6MB", 13_600_000),
            ("1.85 MB", 1_850_000),
            ("999kB", 999_000),
            ("7.2 GB", 7_200_000_000),
            ("1.25TB", 1_250_000_000_000),
            ("2TiB", 2_199_023_255_552),
            (" 512MiB ", 536_870_912),
        ] {
            assert_eq!(parse_size(text), Some(bytes), "{text}");
        }
        for text in ["--", "", "MB", "N/A", "1.2.3MB", "5 potatoes"] {
            assert_eq!(parse_size(text), None, "{text}");
        }
        assert_eq!(parse_pair_sizes("1kB / --"), (Some(1000), None));
        assert_eq!(parse_pair_sizes(""), (None, None));
    }
}
