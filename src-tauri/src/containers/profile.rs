//! Сведения об одном контейнере и полное описание ресурса.

use super::actions::{check_existing, check_name, noun, Session};
use super::lists::{json_text, runtime_of};
use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::container_runtime::run_container_log_command;
use crate::models::*;
use crate::ssh::{error_text, quote_shell, with_client};
use crate::storage::Store;
use serde_json::Value;

/// Сколько последних строк журнала показывают сведения.
const JOURNAL_LINES: u32 = 200;

/// Сведения о контейнере и последние строки его журнала. Ничего не меняет.
///
/// Журнал, который программа не отдаёт (другой драйвер журналов), — не ошибка
/// сведений: причина лежит рядом с ними.
pub fn read_container(
    store: &Store,
    server_id: &str,
    container: &str,
    operation_id: Option<&str>,
) -> Result<ContainerProfile, String> {
    check_name(container)?;
    with_client(store, server_id, operation_id, |client, profile| {
        let mut session = Session::open(client, profile, store)?;
        let found = session.container(container)?.ok_or_else(|| {
            ContainerFailure::new(ContainerReason::NotFound, container).into_error()
        })?;
        let program = session.runtime.program.clone();
        let mut read = |command: String| {
            run_container_log_command(session.client, profile, store, &session.runtime, &command)
        };
        let description = read(format!(
            "{program} container inspect -- {}",
            quote_shell(container)
        ))?;
        let journal = read(crate::logs::container_log_command(
            &program,
            container,
            JOURNAL_LINES,
        ));
        session.client.check_cancelled()?;
        let mut result = parse_profile(found, &description);
        match journal {
            Ok(text) => result.journal = Some(text.lines().map(str::to_string).collect()),
            Err(error) => result.journal_error = Some(error_text(&error)),
        }
        Ok(result)
    })
}

/// Полное описание ресурса в том виде, в каком его печатает программа. В нём
/// видны и значения переменных окружения.
pub fn inspect_resource(
    store: &Store,
    server_id: &str,
    kind: ResourceKind,
    name: &str,
    operation_id: Option<&str>,
) -> Result<String, String> {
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

/// Разбирает описание `container inspect`. Чего в нём нет, того нет и в
/// сведениях.
fn parse_profile(container: Container, description: &str) -> ContainerProfile {
    let document = serde_json::from_str::<Value>(description).unwrap_or_default();
    let value = document.get(0).unwrap_or(&Value::Null);
    let config = &value["Config"];
    let host = &value["HostConfig"];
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
    ContainerProfile {
        container,
        command: (!command.is_empty()).then(|| command.join(" ")),
        mounts,
        networks: value["NetworkSettings"]["Networks"]
            .as_object()
            .map(|networks| networks.keys().cloned().collect())
            .unwrap_or_default(),
        environment,
        memory_limit_bytes: host["Memory"].as_u64().filter(|bytes| *bytes > 0),
        cpu_limit: host["NanoCpus"]
            .as_f64()
            .filter(|cpus| *cpus > 0.0)
            .map(|cpus| (cpus / 1e9).to_string()),
        journal: None,
        journal_error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            exit_code: None,
            ports: Vec::new(),
            restart_policy: None,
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
        );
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

    /// Описание, которое не разобрать, оставляет сведения пустыми.
    #[test]
    fn missing_details_are_not_invented() {
        for text in [
            "",
            "[]",
            "[{\"Config\":{\"Entrypoint\":null,\"Cmd\":null},\"HostConfig\":{\"Memory\":0}}]",
        ] {
            let profile = parse_profile(container(), text);
            assert_eq!(
                (&profile.command, profile.memory_limit_bytes),
                (&None, None)
            );
            assert!(profile.environment.is_empty() && profile.mounts.is_empty());
        }
        let podman = parse_profile(
            container(),
            "[{\"Config\":{\"Entrypoint\":\"/entry\",\"Cmd\":[\"x\"]}}]",
        );
        assert_eq!(podman.command.as_deref(), Some("/entry x"));
    }
}
