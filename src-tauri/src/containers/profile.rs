//! Сведения об одном контейнере и полное описание ресурса.

use super::actions::{check_existing, check_name, noun, Session};
use super::lists::runtime_of;
use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::container_items::json_text;
use crate::container_items::Container;
use crate::container_runtime::{self, run_container_log_command};
use crate::containers::{ContainerMount, ContainerProfile, ResourceKind};
use crate::ssh::{command_error, quote_shell, with_client, COMMAND_TIMEOUT};
use crate::storage::Store;
use crate::AppError;
use serde_json::Value;

/// Сколько последних строк журнала показывают сведения.
const JOURNAL_LINES: u32 = 200;
/// Предел чтения журнала. Docker делит записи по 16 КБ, и двести таких сюда
/// помещаются: иначе пропал бы конец, ради которого журнал и открывают.
const JOURNAL_READ_BYTES: usize = 4 * 1024 * 1024;
/// Сколько байт журнала, считая с конца, уходит в интерфейс.
const JOURNAL_SHOWN_BYTES: usize = 1024 * 1024;

/// Сведения о контейнере и последние строки его журнала. Ничего не меняет.
///
/// Журнал, который программа не отдаёт (другой драйвер журналов), — не ошибка
/// сведений: причина лежит рядом с ними.
pub fn read_container(
    store: &Store,
    server_id: &str,
    container: &str,
    operation_id: Option<&str>,
) -> Result<ContainerProfile, AppError> {
    check_name(container)?;
    with_client(store, server_id, operation_id, |client, profile| {
        let mut session = Session::open(client, profile, store)?;
        let found = session.container(container)?.ok_or_else(|| {
            AppError::from(ContainerFailure::new(ContainerReason::NotFound, container))
        })?;
        let program = session.runtime.program.clone();
        let description = run_container_log_command(
            session.client,
            profile,
            store,
            &session.runtime,
            &format!("{program} container inspect -- {}", quote_shell(container)),
        )?;
        let journal = container_runtime::run(
            session.client,
            profile,
            store,
            &session.runtime,
            &container_runtime::container_log_command(&program, container, JOURNAL_LINES),
            Some(JOURNAL_READ_BYTES),
            COMMAND_TIMEOUT,
        )
        .and_then(|output| {
            if output.exit_code == 0 {
                Ok(output.stdout)
            } else {
                Err(command_error(&output).into())
            }
        });
        session.client.check_cancelled()?;
        let mut result = parse_profile(found, &description).ok_or_else(|| {
            let detail = "The description of the container could not be read".to_string();
            let failure = ContainerFailure::new(ContainerReason::Failed, container);
            AppError::from(ContainerFailure { detail, ..failure })
        })?;
        match journal {
            Ok(text) => result.journal = Some(last_lines(&text, JOURNAL_SHOWN_BYTES)),
            Err(error) => result.journal_error = Some(error.to_string()),
        }
        Ok(result)
    })
}

/// Последние строки текста, которые вместе не длиннее `limit` байт. Самая
/// последняя есть всегда, хотя бы своим концом.
fn last_lines(text: &str, limit: usize) -> Vec<String> {
    let mut start = text.len().saturating_sub(limit);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let tail = &text[start..];
    let whole = start == 0 || text[..start].ends_with('\n');
    // Первая строка разрезана; если она не единственная, она не нужна.
    let kept = match tail.trim_end_matches('\n').split_once('\n') {
        Some((_, rest)) if !whole => rest,
        _ => tail,
    };
    kept.lines().map(str::to_string).collect()
}

/// Полное описание ресурса в том виде, в каком его печатает программа. В нём
/// видны и значения переменных окружения.
pub fn inspect_resource(
    store: &Store,
    server_id: &str,
    kind: ResourceKind,
    name: &str,
    operation_id: Option<&str>,
) -> Result<String, AppError> {
    check_existing(kind, name)?;
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = runtime_of(client)?;
        let command = format!(
            "{} {} inspect -- {}",
            runtime.program,
            noun(kind),
            quote_shell(name)
        );
        run_container_log_command(client, profile, store, &runtime, &command)
    })
}

/// Список строк в поле; `null` и отсутствие — пустой список.
fn texts(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// Слово команды так, как его набрали бы в поле: с кавычками, если без них
/// оно распалось бы.
fn shown_word(word: &str) -> String {
    let plain = |ch: char| ch.is_ascii_alphanumeric() || "_./:=@%+,-".contains(ch);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_string()
    } else {
        quote_shell(word)
    }
}

/// Предел процессоров: `--cpus` или отношение `--cpu-quota` к периоду, который
/// без указания равен 0,1 с. `None` — предела нет.
fn cpu_limit(host: &Value) -> Option<String> {
    let number = |key: &str| host[key].as_f64().filter(|value| *value > 0.0);
    let cpus = number("NanoCpus").map(|cpus| cpus / 1e9).or_else(|| {
        number("CpuQuota").map(|quota| quota / number("CpuPeriod").unwrap_or(100_000.0))
    });
    cpus.map(|cpus| cpus.to_string())
}

/// Разбирает описание `container inspect`. `None` — это не описание: иначе
/// экран сообщил бы, что у контейнера нет ни томов, ни ограничений.
fn parse_profile(container: Container, description: &str) -> Option<ContainerProfile> {
    let document = serde_json::from_str::<Value>(description).ok()?;
    let value = document.get(0)?;
    let config = &value["Config"];
    let host = &value["HostConfig"];
    if !config.is_object() || !host.is_object() {
        return None;
    }
    // Точку входа Podman 4 пишет строкой, остальные — списком.
    let mut words = match &config["Entrypoint"] {
        Value::String(text) if !text.is_empty() => vec![text.clone()],
        other => texts(Some(other)),
    };
    words.extend(texts(config.get("Cmd")));
    let command = words
        .iter()
        .map(|word| shown_word(word))
        .collect::<Vec<_>>();
    let mounts = value["Mounts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|mount| {
            let name = json_text(mount, "Name");
            ContainerMount {
                source: if name.is_empty() {
                    json_text(mount, "Source")
                } else {
                    name
                },
                destination: json_text(mount, "Destination"),
                read_only: mount["RW"] == Value::Bool(false),
            }
        })
        .collect();
    let mut environment = texts(config.get("Env"))
        .iter()
        .map(|entry| entry.split('=').next().unwrap_or_default().to_string())
        .collect::<Vec<_>>();
    environment.sort();
    Some(ContainerProfile {
        container,
        command: (!command.is_empty()).then(|| command.join(" ")),
        mounts,
        networks: value["NetworkSettings"]["Networks"]
            .as_object()
            .map(|networks| networks.keys().cloned().collect())
            .unwrap_or_default(),
        environment,
        memory_limit_bytes: host["Memory"].as_u64().filter(|bytes| *bytes > 0),
        cpu_limit: cpu_limit(host),
        journal: None,
        journal_error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container_items::ContainerState;

    /// Контейнер списка, к которому добавляются сведения.
    fn container() -> Container {
        Container {
            id: "aa".to_string(),
            name: "web".to_string(),
            image: "nginx:1".to_string(),
            state: ContainerState::Running,
            state_raw: None,
            health: None,
            started_at: None,
            finished_at: None,
            running_seconds: None,
            exit_code: None,
            out_of_memory: false,
            ports: Vec::new(),
            restart_policy: None,
            auto_remove: false,
            project: None,
        }
    }

    /// Сведения из описания Docker 29; значений переменных в них нет.
    #[test]
    fn a_container_is_described_without_its_secrets() {
        let profile = parse_profile(
            container(),
            r#"[{"HostConfig":{"Memory":67108864,"NanoCpus":500000000},
                "Mounts":[{"Type":"volume","Name":"db","Source":"/var/lib/docker/volumes/db/_data","Destination":"/data","RW":true},
                          {"Type":"bind","Source":"/srv","Destination":"/srv","RW":false}],
                "Config":{"Env":["SECRET=hunter2","PATH=/bin"],"Cmd":["sh","-c","echo a; id"],"Entrypoint":["/entry"]},
                "NetworkSettings":{"Networks":{"shop":{}}}}]"#,
        )
        .unwrap();
        assert_eq!(
            profile.command.as_deref(),
            Some("/entry sh -c 'echo a; id'")
        );
        assert_eq!(profile.environment, ["PATH", "SECRET"]);
        assert!(!format!("{profile:?}").contains("hunter2"));
        assert_eq!(profile.networks, ["shop"]);
        assert_eq!(
            (profile.memory_limit_bytes, profile.cpu_limit.as_deref()),
            (Some(67_108_864), Some("0.5"))
        );
        let mounts = profile.mounts.iter();
        assert_eq!(
            mounts
                .map(|mount| (
                    mount.source.as_str(),
                    mount.destination.as_str(),
                    mount.read_only
                ))
                .collect::<Vec<_>>(),
            [("db", "/data", false), ("/srv", "/srv", true)]
        );
    }

    /// Описание, которое не разобрать, — не контейнер без томов и ограничений.
    #[test]
    fn an_unreadable_description_is_not_an_empty_one() {
        for text in ["", "[]", "[{}]", "[{\"Config\":{}}]"] {
            assert!(parse_profile(container(), text).is_none(), "{text}");
        }
        let bare = parse_profile(
            container(),
            "[{\"Config\":{\"Entrypoint\":null,\"Cmd\":null},\"HostConfig\":{\"Memory\":0,\"NanoCpus\":0,\"CpuQuota\":-1}}]",
        )
        .unwrap();
        assert_eq!(
            (&bare.command, bare.memory_limit_bytes, &bare.cpu_limit),
            (&None, None, &None)
        );
        assert!(bare.environment.is_empty() && bare.mounts.is_empty());
        let podman = parse_profile(
            container(),
            "[{\"Config\":{\"Entrypoint\":\"/entry\",\"Cmd\":[\"x\"]},\"HostConfig\":{}}]",
        )
        .unwrap();
        assert_eq!(podman.command.as_deref(), Some("/entry x"));
    }

    /// Длинный журнал теряет начало, а не конец; буквы не разрезаются.
    #[test]
    fn a_long_journal_keeps_its_end() {
        assert_eq!(last_lines("a\nb\n", 100), ["a", "b"]);
        assert_eq!(last_lines("first\nsecond\nlast\n", 11), ["last"]);
        assert_eq!(last_lines("first\nsecond\nlast\n", 12), ["second", "last"]);
        assert_eq!(last_lines("ошибка", 5), ["ка"]);
        assert!(last_lines("", 5).is_empty());
    }

    /// Предел, заданный квотой, — тоже предел.
    #[test]
    fn a_quota_is_a_processor_limit() {
        let limit = |text: &str| cpu_limit(&serde_json::from_str(text).unwrap());
        assert_eq!(limit(r#"{"NanoCpus":2000000000}"#).as_deref(), Some("2"));
        assert_eq!(
            limit(r#"{"NanoCpus":0,"CpuQuota":50000}"#).as_deref(),
            Some("0.5")
        );
        assert_eq!(
            limit(r#"{"CpuQuota":30000,"CpuPeriod":20000}"#).as_deref(),
            Some("1.5")
        );
        assert_eq!(limit(r#"{"NanoCpus":0,"CpuQuota":0}"#), None);
    }
}
