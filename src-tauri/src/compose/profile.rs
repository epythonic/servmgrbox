//! Сведения о проекте из его файлов и то, что изменит их применение.

use super::projects::Replica;
use super::session::{Prepared, Session};
use crate::compose::{ComposeChanges, ComposeDefinition, ComposeProfile, ComposeTarget};
use crate::compose_failure::{ComposeFailure, ComposeReason};
use crate::compose_target::{compose_command, ComposeProgram};
use crate::container_runtime;
use crate::ssh::{with_client, COMMAND_TIMEOUT};
use crate::storage::Store;
use crate::AppError;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

/// Скрипт, который узнаёт, на что указывают имена образов.
const IMAGES_SCRIPT: &str = include_str!("../scripts/compose_images.sh");
/// Предел его вывода: по строке на образ.
const IMAGES_LIMIT_BYTES: usize = 1024 * 1024;
/// Предел значений в конфигурации на YAML: у проекта из сотни служб их несколько
/// тысяч.
const YAML_LIMIT_EVENTS: usize = 250_000;

/// Сведения о проекте: службы из файлов и что изменит применение. Ничего не
/// меняет. Проект, файлы которого программа не приняла, — отказ с её
/// сообщением; его службы остаются видны в списке.
pub fn read_profile(
    store: &Store,
    server_id: &str,
    target: &ComposeTarget,
    operation_id: Option<&str>,
) -> Result<ComposeProfile, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        let mut session = Session::open(client, profile, store)?;
        let found = session.find(target)?;
        let prepared = session.prepare(&found)?;
        let running = found.running.as_ref();
        let replicas = running.map_or(&[][..], |item| &item.replicas);
        let (name, services) = definitions(&prepared)?;
        let changes = changes(&mut session, &prepared, &services, replicas)?;
        Ok(ComposeProfile {
            name: running.map(|item| item.project.name.clone()).or(name),
            services,
            changes,
        })
    })
}

/// Службы из итоговой конфигурации и имя проекта в ней.
pub(super) fn definitions(
    prepared: &Prepared,
) -> Result<(Option<String>, Vec<ComposeDefinition>), AppError> {
    parse_config(&prepared.config).ok_or_else(|| {
        let source = &prepared.call.source;
        ComposeFailure::with_detail(
            ComposeReason::InvalidFile,
            source.name.as_ref().unwrap_or(&source.directory),
            "The configuration of the project could not be read".to_string(),
        )
        .into()
    })
}

/// Сравнивает файлы с тем, что запущено.
pub(super) fn changes(
    session: &mut Session<'_>,
    prepared: &Prepared,
    services: &[ComposeDefinition],
    replicas: &[Replica],
) -> Result<ComposeChanges, AppError> {
    let call = &prepared.call;
    // podman-compose хеш служб не печатает.
    let hashes = if call.program == ComposeProgram::Podman {
        None
    } else {
        let command = compose_command(call.program, &call.source, "config --hash '*'");
        let output = session.run(call.as_root, &command, COMMAND_TIMEOUT)?;
        (output.exit_code == 0).then(|| parse_hashes(&output.stdout))
    };
    let images = current_images(session, replicas)?;
    Ok(compare(services, hashes.as_ref(), replicas, &images))
}

/// На что сейчас указывают имена образов, из которых созданы контейнеры.
/// Имени, которого больше нет, нет и здесь. Среда, которая не ответила, —
/// ошибка: иначе все службы были бы названы пересоздаваемыми.
fn current_images(
    session: &mut Session<'_>,
    replicas: &[Replica],
) -> Result<HashMap<String, String>, AppError> {
    let names = replicas
        .iter()
        .map(|item| item.image_name.as_str())
        .filter(|name| !name.is_empty())
        .collect::<BTreeSet<_>>();
    if names.is_empty() {
        return Ok(HashMap::new());
    }
    let mut arguments = vec![session.runtime.program.clone()];
    arguments.extend(names.iter().map(|name| (*name).to_string()));
    let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
    let output = container_runtime::run_script(
        session.client,
        session.profile,
        session.store,
        &session.runtime,
        IMAGES_SCRIPT,
        &arguments,
        IMAGES_LIMIT_BYTES,
    )?;
    Ok(names
        .into_iter()
        .zip(output.lines())
        .filter(|(_, id)| !id.is_empty())
        .map(|(name, id)| (name.to_string(), id.to_string()))
        .collect())
}

/// Хеши служб из вывода `config --hash`: служба и хеш через пробел.
fn parse_hashes(output: &str) -> HashMap<String, String> {
    output
        .lines()
        .filter_map(|line| line.trim().split_once(' '))
        .map(|(service, hash)| (service.to_string(), hash.trim().to_string()))
        .collect()
}

/// Что изменит применение файлов. Без хешей известно только, каких служб ещё
/// нет: остальное названо непредсказуемым.
fn compare(
    services: &[ComposeDefinition],
    hashes: Option<&HashMap<String, String>>,
    replicas: &[Replica],
    images: &HashMap<String, String>,
) -> ComposeChanges {
    let mut changes = ComposeChanges {
        predictable: hashes.is_some(),
        ..ComposeChanges::default()
    };
    for definition in services {
        let name = &definition.name;
        let existing = replicas
            .iter()
            .filter(|item| item.service == *name)
            .collect::<Vec<_>>();
        let wanted = definition.replicas.unwrap_or(1) as usize;
        if existing.len() < wanted {
            changes.created.push(name.clone());
        } else if existing.len() > wanted {
            changes.reduced.push(name.clone());
        }
        let Some(hashes) = hashes else { continue };
        let outdated = |item: &&Replica| {
            let id = images.get(&item.image_name);
            item.hash.as_ref() != hashes.get(name)
                || id.is_none_or(|id| short(id) != short(&item.image_id))
        };
        if existing.iter().any(outdated) {
            changes.recreated.push(name.clone());
        }
    }
    let known = |service: &String| services.iter().any(|item| item.name == *service);
    changes.unlisted = replicas
        .iter()
        .map(|item| item.service.clone())
        .filter(|service| !known(service))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    changes
}

/// Идентификатор образа без вида отпечатка: Podman его не пишет.
fn short(id: &str) -> &str {
    id.strip_prefix("sha256:").unwrap_or(id)
}

/// Имена из списка или из ключей словаря: Compose допускает обе записи. У
/// списка переменных отрезано значение.
fn names(value: &Value) -> Vec<String> {
    let mut names = match value {
        Value::Object(entries) => entries.keys().cloned().collect::<Vec<_>>(),
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|item| item.split('=').next().unwrap_or(item).to_string())
            .collect(),
        _ => Vec::new(),
    };
    names.sort();
    names
}

/// Читает YAML с сервера; `None`, если это не он или он раздут ссылками: несколько
/// строк с якорями разворачиваются в миллионы значений.
fn read_yaml(text: &str) -> Option<Value> {
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! { max_events: YAML_LIMIT_EVENTS },
        // `012` в образе или переменной — текст, а не число двенадцать.
        leading_zero_numbers_as_strings: true,
    };
    serde_saphyr::from_str_with_options(text, options).ok()
}

/// Разбирает итоговую конфигурацию, JSON или YAML. `None` — это не она.
pub(super) fn parse_config(text: &str) -> Option<(Option<String>, Vec<ComposeDefinition>)> {
    let value = serde_json::from_str::<Value>(text)
        .ok()
        .or_else(|| read_yaml(text))?;
    let services = value.get("services")?.as_object()?;
    let count = |value: &Value| value.as_u64().and_then(|count| u32::try_from(count).ok());
    let mut found = services
        .iter()
        .map(|(name, service)| ComposeDefinition {
            name: name.clone(),
            image: service["image"].as_str().map(str::to_string),
            built: !service["build"].is_null(),
            depends_on: names(&service["depends_on"]),
            environment: names(&service["environment"]),
            replicas: count(&service["scale"]).or_else(|| count(&service["deploy"]["replicas"])),
        })
        .collect::<Vec<_>>();
    found.sort_by(|left, right| left.name.cmp(&right.name));
    let name = value.get("name").and_then(Value::as_str);
    Some((name.map(str::to_string), found))
}

#[cfg(test)]
mod tests {
    use super::super::projects::tests::{labels, output, projects};
    use super::*;

    /// JSON нового Compose и YAML старых читаются одинаково; значений
    /// переменных среди имён нет.
    #[test]
    fn both_forms_of_the_configuration_are_read() {
        let json = r#"{"name":"shop","services":{"web":{"image":"nginx","depends_on":{"db":{"condition":"x"}},"environment":{"SECRET":"hunter2","A":null},"deploy":{"replicas":2}},"db":{"build":{"context":"."}}}}"#;
        let yaml = "services:\n  web:\n    image: nginx\n    depends_on: [db]\n    environment:\n    - SECRET=hunter2\n    - A\n    scale: 2\n  db:\n    build: .\nversion: '3'\n";
        let (name, services) = parse_config(json).unwrap();
        assert_eq!(name.as_deref(), Some("shop"));
        assert_eq!(parse_config(yaml), Some((None, services.clone())));
        assert!(services[0].built && services[0].image.is_none());
        let web = &services[1];
        assert_eq!(
            (
                web.depends_on.join(","),
                web.environment.join(","),
                web.replicas
            ),
            ("db".to_string(), "A,SECRET".to_string(), Some(2))
        );
        assert!(!format!("{services:?}").contains("hunter2"));
        for text in ["", "help text", "services: []", "{}"] {
            assert_eq!(parse_config(text), None, "{text}");
        }
    }

    /// Общие настройки, вынесенные в якорь, достаются службе, а раздутый и
    /// бесконечно вложенный текст отклоняется быстро.
    #[test]
    fn anchors_are_merged_and_bombs_are_refused() {
        let yaml = "x-common: &common\n  image: nginx:012\nservices:\n  web:\n    <<: *common\n    scale: 2\n";
        let (_, services) = parse_config(yaml).unwrap();
        assert_eq!(services[0].image.as_deref(), Some("nginx:012"));
        assert_eq!(services[0].replicas, Some(2));

        let mut bomb = "a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n".to_string();
        for level in 1..9 {
            let links = vec![format!("*a{}", level - 1); 10].join(", ");
            bomb.push_str(&format!("a{level}: &a{level} [{links}]\n"));
        }
        let begun = std::time::Instant::now();
        for text in [bomb, "[".repeat(1_000_000)] {
            assert_eq!(parse_config(&text), None);
        }
        assert!(begun.elapsed().as_secs() < 10, "{:?}", begun.elapsed());
    }

    /// Служба из файла с этим числом копий.
    fn definition(name: &str, replicas: Option<u32>) -> ComposeDefinition {
        ComposeDefinition {
            name: name.to_string(),
            replicas,
            ..ComposeDefinition::default()
        }
    }

    /// Пересоздаются службы с другим хешем или с новым образом под тем же
    /// именем; лишние копии названы отдельно.
    #[test]
    fn the_changes_name_only_what_changes() {
        let text = output(&[
            ("w", labels("shop", "web", 1), "running"),
            ("d", labels("shop", "db", 1), "running"),
            ("c1", labels("shop", "cache", 1), "running"),
            ("c2", labels("shop", "cache", 2), "running"),
            ("o", labels("shop", "old", 1), "running"),
        ]);
        let replicas = projects(&text).remove(0).replicas;
        let services = ["cache", "db", "new", "web"]
            .map(|name| definition(name, None))
            .to_vec();
        let hashes = parse_hashes("db db-hash\nweb changed\ncache cache-hash\nnew x\n");
        let images = HashMap::from([("alpine:3".to_string(), "1".to_string())]);
        let found = compare(&services, Some(&hashes), &replicas, &images);
        assert_eq!(found.recreated, ["web"]);
        assert_eq!(found.created, ["new"]);
        assert_eq!(found.reduced, ["cache"]);
        assert_eq!(found.unlisted, ["old"]);
        assert!(found.predictable);

        // Имя образа указывает на другой образ или ни на что.
        for images in [
            HashMap::from([("alpine:3".to_string(), "sha256:2".to_string())]),
            HashMap::new(),
        ] {
            let found = compare(&services, Some(&hashes), &replicas, &images);
            assert_eq!(found.recreated, ["cache", "db", "web"]);
        }
        let blind = compare(&services, None, &replicas, &images);
        assert!(!blind.predictable && blind.recreated.is_empty());
        assert_eq!(blind.created, ["new"]);
    }
}
