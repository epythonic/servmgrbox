//! Запущенные проекты Compose по меткам их контейнеров.
//!
//! Файлы для этого не нужны: проект виден, где бы он ни лежал и под каким бы
//! именем его ни запустили, даже если его папки больше нет.

use crate::compose::{ComposeList, ComposeProject, ComposeService};
use crate::compose_failure::{ComposeFailure, ComposeReason};
use crate::compose_target::{find_program, newest_sources, ComposeSource};
use crate::container_items::Container;
use crate::container_items::{json_text, parse_containers, read_items, records, ITEM_LIMIT};
use crate::container_runtime::find;
use crate::models::ServerProfile;
use crate::ssh::{with_client, ContainerRuntime, SshClient};
use crate::storage::Store;
use crate::AppError;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// Метка с именем проекта.
const PROJECT: &str = "com.docker.compose.project";

/// Контейнер проекта вместе с тем, что нужно для сравнения с файлами.
#[derive(Debug, Clone)]
pub(super) struct Replica {
    pub container: Container,
    /// Служба, которую он выполняет.
    pub service: String,
    /// Номер копии; по нему копии стоят по порядку.
    number: u32,
    /// Хеш настроек службы, с которыми он создан.
    pub hash: Option<String>,
    /// Имя образа и идентификатор, на который оно тогда указывало.
    pub image_name: String,
    pub image_id: String,
}

/// Проект вместе с тем, чего интерфейс не видит.
#[derive(Debug, Clone)]
pub(super) struct RunningProject {
    pub project: ComposeProject,
    /// Как назвать его программе; `None` — метки этого не позволяют.
    pub source: Option<ComposeSource>,
    pub replicas: Vec<Replica>,
}

/// Среда контейнеров сервера; её отсутствие — отказ `Unavailable`.
pub(super) fn runtime_of(client: &mut SshClient) -> Result<ContainerRuntime, AppError> {
    find(client)?.map_err(|detail| {
        ComposeFailure::with_detail(ComposeReason::Unavailable, "", detail).into()
    })
}

/// Копии служб из записей скрипта. Разовые контейнеры, запущенные через `run`,
/// копиями службы не считаются.
fn replicas(parts: &HashMap<&str, Vec<&str>>) -> Vec<(String, Replica)> {
    let containers = parse_containers(parts)
        .into_iter()
        .map(|container| (container.id.clone(), container))
        .collect::<HashMap<_, _>>();
    records(parts, "states")
        .iter()
        .filter_map(|state| {
            let labels = &state["Labels"];
            let label = |key: &str| json_text(labels, &format!("com.docker.compose.{key}"));
            if label("oneoff").eq_ignore_ascii_case("true") {
                return None;
            }
            let container = containers.get(&json_text(state, "ID"))?.clone();
            let replica = Replica {
                container,
                service: label("service"),
                number: label("container-number").parse().unwrap_or(0),
                hash: Some(label("config-hash")).filter(|hash| !hash.is_empty()),
                image_name: json_text(state, "ImageName"),
                image_id: json_text(state, "Image"),
            };
            Some((json_text(labels, PROJECT), replica))
        })
        .collect()
}

/// Собирает проекты из записей скрипта, по имени.
fn parse_projects(parts: &HashMap<&str, Vec<&str>>) -> Vec<RunningProject> {
    let states = records(parts, "states");
    let mut sources = newest_sources(&states)
        .into_iter()
        .map(|source| (source.name.clone().unwrap_or_default(), source))
        .collect::<HashMap<_, _>>();
    let mut projects: BTreeMap<String, Vec<Replica>> = BTreeMap::new();
    for (name, replica) in replicas(parts) {
        projects.entry(name).or_default().push(replica);
    }
    projects
        .into_iter()
        .map(|(name, mut replicas)| {
            replicas.sort_by(|left, right| {
                (&left.service, left.number).cmp(&(&right.service, right.number))
            });
            let source = sources.remove(&name);
            RunningProject {
                project: ComposeProject {
                    directory: source.as_ref().map(|source| source.directory.clone()),
                    files: source
                        .as_ref()
                        .map(|source| source.files.clone())
                        .unwrap_or_default(),
                    mixed_files: names_different_files(&states, &name),
                    services: services(&replicas),
                    name,
                },
                source,
                replicas,
            }
        })
        .collect()
}

/// Называют ли контейнеры проекта разные файлы: часть служб создали иначе.
fn names_different_files(states: &[Value], name: &str) -> bool {
    let mut files = states
        .iter()
        .map(|state| &state["Labels"])
        .filter(|labels| json_text(labels, PROJECT) == name)
        .map(|labels| json_text(labels, "com.docker.compose.project.config_files"));
    let first = files.next();
    files.any(|other| Some(other) != first)
}

/// Службы с их копиями. Копии уже стоят по службе и номеру.
fn services(replicas: &[Replica]) -> Vec<ComposeService> {
    replicas
        .chunk_by(|left, right| left.service == right.service)
        .map(|same| ComposeService {
            name: same[0].service.clone(),
            containers: same.iter().map(|item| item.container.clone()).collect(),
        })
        .collect()
}

/// Читает все запущенные проекты; второе значение — поместились не все.
pub(super) fn read_projects(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
) -> Result<(Vec<RunningProject>, bool), AppError> {
    let answer = read_items(client, profile, store, runtime, "compose", "")?;
    let parts = answer.parts();
    let truncated =
        parts.contains_key("cut") || parts.get("items").is_some_and(|i| i.len() > ITEM_LIMIT);
    Ok((parse_projects(&parts), truncated))
}

/// Запущенный проект с этим именем; `None` — его нет.
pub(super) fn read_project(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    name: &str,
) -> Result<Option<RunningProject>, AppError> {
    let (projects, _) = read_projects(client, profile, store, runtime)?;
    Ok(projects.into_iter().find(|item| item.project.name == name))
}

/// Запущенные проекты сервера с состоянием служб и программа Compose.
pub fn list_projects(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ComposeList, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = runtime_of(client)?;
        let (projects, truncated) = read_projects(client, profile, store, &runtime)?;
        let program = find_program(client, profile, store, &runtime)?;
        Ok(ComposeList {
            program: program.map(|program| program.call().to_string()),
            by_name: program.is_some_and(|program| program.works_by_name()),
            projects: projects.into_iter().map(|item| item.project).collect(),
            truncated,
        })
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::container_items::ContainerState;
    use crate::script_output::sections;
    use serde_json::json;

    /// Записи скрипта о контейнерах: имя, метки и состояние каждого.
    pub(crate) fn output(containers: &[(&str, Value, &str)]) -> String {
        let mut text = "M items\n".to_string();
        for (name, _, _) in containers {
            text.push_str(&format!(
                "{}\n",
                json!({ "ID": name, "Names": name, "Image": "x", "Ports": "" })
            ));
        }
        text.push_str("M states\n");
        for (name, labels, status) in containers {
            text.push_str(&format!("{}\n", json!({ "ID": name, "State": { "Status": status, "ExitCode": 3 }, "Labels": labels, "Image": "sha256:1", "ImageName": "alpine:3", "Created": "2026-12-24T12:00:00Z" })));
        }
        text.push_str("M end\n");
        text
    }

    /// Метки копии службы.
    pub(crate) fn labels(project: &str, service: &str, number: u32) -> Value {
        json!({
            "com.docker.compose.project": project,
            "com.docker.compose.service": service,
            "com.docker.compose.container-number": number.to_string(),
            "com.docker.compose.oneoff": "False",
            "com.docker.compose.config-hash": format!("{service}-hash"),
            "com.docker.compose.project.working_dir": "/srv/shop",
            "com.docker.compose.project.config_files": "compose.yml",
        })
    }

    /// Проекты из записей скрипта.
    pub(crate) fn projects(text: &str) -> Vec<RunningProject> {
        parse_projects(&sections(text, "M"))
    }

    /// Контейнеры собраны по проектам и службам, копии стоят по номеру, а
    /// разовый запуск копией не считается.
    #[test]
    fn containers_are_grouped_into_projects() {
        let mut once = labels("shop", "web", 1);
        once["com.docker.compose.oneoff"] = json!("True");
        let text = output(&[
            ("w10", labels("shop", "web", 10), "running"),
            ("w2", labels("shop", "web", 2), "exited"),
            ("run", once, "running"),
            ("s", labels("staging", "web", 1), "running"),
            ("d", labels("shop", "db", 1), "exited"),
        ]);
        let found = projects(&text);
        let names = found.iter().map(|item| item.project.name.as_str());
        assert_eq!(names.collect::<Vec<_>>(), ["shop", "staging"]);
        let shop = &found[0].project;
        assert_eq!(shop.files, ["/srv/shop/compose.yml"]);
        let services = shop
            .services
            .iter()
            .map(|service| {
                let ids = service.containers.iter().map(|item| item.id.as_str());
                (service.name.as_str(), ids.collect::<Vec<_>>())
            })
            .collect::<Vec<_>>();
        assert_eq!(services, [("db", vec!["d"]), ("web", vec!["w2", "w10"])]);
        let db = &shop.services[0].containers[0];
        assert_eq!((db.state, db.exit_code), (ContainerState::Exited, Some(3)));
        assert!(!shop.mixed_files);
    }

    /// Проект виден и тогда, когда метки не говорят, из чего он собран, а
    /// разные файлы у контейнеров замечены.
    #[test]
    fn a_project_without_files_is_still_shown() {
        let mut bare = labels("old", "web", 1);
        bare["com.docker.compose.project.config_files"] = json!("");
        let mut other = labels("shop", "db", 1);
        other["com.docker.compose.project.config_files"] = json!("compose.yml,extra.yml");
        let text = output(&[
            ("o", bare, "running"),
            ("w", labels("shop", "web", 1), "running"),
            ("d", other, "running"),
        ]);
        let found = projects(&text);
        assert!(found[0].source.is_none() && found[0].project.directory.is_none());
        assert!(found[1].project.mixed_files && found[1].source.is_some());
    }
}
