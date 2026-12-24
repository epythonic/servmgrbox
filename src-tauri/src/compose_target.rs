//! Проект Compose: из чего он собран и как назвать его программе.
//!
//! Программа записывает в метки контейнеров имя проекта, его папку и все файлы,
//! из которых он собран. Действие обязано получить те же самые: с одним файлом
//! вместо двух она молча пересоздаёт службы без настроек из второго.

use crate::container_items::{json_text, read_items, records};
use crate::container_runtime;
use crate::models::ServerProfile;
use crate::script_output::sections;
use crate::ssh::{quote_shell, ContainerRuntime, SshClient, COMMAND_TIMEOUT};
use crate::storage::Store;
use crate::sudo::run_as;
use serde_json::Value;
use std::collections::BTreeMap;

/// Ошибка, когда на сервере нет ни одной программы Compose.
pub(crate) const NO_COMPOSE: &str = "Docker Compose is unavailable";
/// Имена, которые программа находит в папке сама, вместе с дополнительным
/// файлом и тем, что перечислено в `COMPOSE_FILE`; первое найденное главнее.
pub(crate) const DEFAULT_FILES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yml",
    "docker-compose.yaml",
];
/// Печатает, какой программой Compose пользоваться; порядок — по новизне.
const FIND_PROGRAM: &str = "if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then echo plugin; elif command -v docker-compose >/dev/null 2>&1; then echo standalone; elif command -v podman-compose >/dev/null 2>&1; then echo podman; fi";

/// Программа Compose на сервере.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ComposeProgram {
    /// `docker compose`.
    Plugin,
    /// Отдельная `docker-compose`.
    Standalone,
    /// `podman-compose`: не знает `--project-directory` и `--hash`.
    Podman,
}

impl ComposeProgram {
    /// Начало команды.
    pub(crate) fn call(self) -> &'static str {
        match self {
            Self::Plugin => "docker compose",
            Self::Standalone => "docker-compose",
            Self::Podman => "podman-compose",
        }
    }

    /// Умеет ли останавливать, запускать и удалять проект по одному имени, без
    /// его файлов.
    pub(crate) fn works_by_name(self) -> bool {
        self == Self::Plugin
    }
}

/// Находит программу Compose; `None` — на сервере её нет. Ищет с теми же
/// правами, с которыми пойдёт действие: дополнение Docker может стоять в
/// домашней папке, и root его не увидит.
pub(crate) fn find_program(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    as_root: bool,
) -> Result<Option<ComposeProgram>, String> {
    let output = run_as(
        client,
        profile,
        store,
        as_root,
        FIND_PROGRAM,
        None,
        COMMAND_TIMEOUT,
    )?;
    Ok(match output.stdout.trim() {
        "plugin" => Some(ComposeProgram::Plugin),
        "standalone" => Some(ComposeProgram::Standalone),
        "podman" => Some(ComposeProgram::Podman),
        _ => None,
    })
}

/// Из чего собран проект.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ComposeSource {
    /// Имя запущенного проекта; у незапущенного его определит программа.
    pub name: Option<String>,
    /// Папка проекта: от неё программа считает относительные пути.
    pub directory: String,
    /// Полные пути файлов по порядку слияния. Пусто — программа находит их в
    /// папке сама.
    pub files: Vec<String>,
    /// Файлы переменных, заданные при запуске.
    pub environment_files: Vec<String>,
}

/// Годится ли путь с сервера: полный и в одну строку.
fn is_path(path: &str) -> bool {
    path.starts_with('/') && !path.chars().any(char::is_control)
}

/// Годится ли имя проекта. Программа допускает строчные буквы, цифры, дефис и
/// подчёркивание; старые версии — ещё и прописные с точкой.
pub(crate) fn is_project_name(name: &str) -> bool {
    name.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_.-".contains(ch))
}

/// Пути из метки: они перечислены через запятую, а относительные считаются от
/// папки проекта.
fn label_paths(labels: &Value, key: &str, directory: &str) -> Vec<String> {
    json_text(labels, key)
        .split(',')
        .filter(|path| !path.is_empty())
        .map(|path| {
            if path.starts_with('/') {
                path.to_string()
            } else {
                format!(
                    "{}/{}",
                    directory.trim_end_matches('/'),
                    path.trim_start_matches("./")
                )
            }
        })
        .collect()
}

impl ComposeSource {
    /// Проект из меток его контейнера; `None` — метки не дают его назвать.
    pub(crate) fn from_labels(labels: &Value) -> Option<Self> {
        let name = json_text(labels, "com.docker.compose.project");
        let directory = json_text(labels, "com.docker.compose.project.working_dir");
        let paths = |key| label_paths(labels, key, &directory);
        let files = paths("com.docker.compose.project.config_files");
        let environment_files = paths("com.docker.compose.project.environment_file");
        let sound = is_project_name(&name)
            && is_path(&directory)
            && !files.is_empty()
            && files.iter().chain(&environment_files).all(|p| is_path(p));
        sound.then_some(Self {
            name: Some(name),
            directory,
            files,
            environment_files,
        })
    }

    /// Запущенный проект, названный одним именем: файлы испорчены или исчезли.
    pub(crate) fn by_name(name: &str) -> Self {
        Self {
            name: Some(name.to_string()),
            directory: "/".to_string(),
            files: Vec::new(),
            environment_files: Vec::new(),
        }
    }

    /// Незапущенный проект по его файлу. Стандартное имя программа найдёт в
    /// папке сама, и тогда же прочтёт дополнительный файл.
    pub(crate) fn from_file(path: &str) -> Result<Self, String> {
        let parts = path.rsplit_once('/').filter(|_| is_path(path));
        let Some((directory, file)) = parts.filter(|(_, file)| !file.is_empty()) else {
            return Err("Choose a valid Compose file".to_string());
        };
        Ok(Self {
            name: None,
            directory: if directory.is_empty() { "/" } else { directory }.to_string(),
            files: if DEFAULT_FILES.contains(&file) {
                Vec::new()
            } else {
                vec![path.to_string()]
            },
            environment_files: Vec::new(),
        })
    }
}

/// Команда Compose для проекта. Действие получает ровно то, с чем проект
/// запускали.
pub(crate) fn compose_command(
    program: ComposeProgram,
    source: &ComposeSource,
    arguments: &str,
) -> String {
    let directory = quote_shell(&source.directory);
    let mut command = program.call().to_string();
    if let Some(name) = &source.name {
        command.push_str(&format!(" -p {}", quote_shell(name)));
    }
    // Из своей папки программа сама находит файлы незапущенного проекта, а у
    // podman-compose другого способа назвать папку нет. Проект, названный одним
    // именем, вызывается из корня: в домашней папке программа нашла бы чужой
    // файл.
    let from_directory =
        source.name.is_none() || source.files.is_empty() || program == ComposeProgram::Podman;
    if !from_directory {
        command.push_str(&format!(" --project-directory {directory}"));
    }
    for (option, paths) in [
        ("-f", &source.files),
        ("--env-file", &source.environment_files),
    ] {
        for path in paths {
            command.push_str(&format!(" {option} {}", quote_shell(path)));
        }
    }
    command.push(' ');
    command.push_str(arguments);
    if from_directory {
        format!("cd -- {directory} && {command}")
    } else {
        command
    }
}

/// Запущенные проекты по меткам контейнеров. Если контейнеры одного проекта
/// называют разные файлы, верен самый новый.
pub(crate) fn running_sources(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
) -> Result<Vec<ComposeSource>, String> {
    let (output, mark) = read_items(client, profile, store, runtime, "compose", "")?;
    Ok(newest_sources(&records(
        &sections(&output, &mark),
        "states",
    )))
}

/// Источник каждого проекта из записей о контейнерах.
pub(crate) fn newest_sources(states: &[Value]) -> Vec<ComposeSource> {
    let mut newest: BTreeMap<String, (String, ComposeSource)> = BTreeMap::new();
    for state in states {
        let created = json_text(state, "Created");
        let Some(source) = ComposeSource::from_labels(&state["Labels"]) else {
            continue;
        };
        let name = source.name.clone().unwrap_or_default();
        // Время записано по образцу `2026-12-24T12:22:18Z` и сравнивается как текст.
        if newest.get(&name).is_none_or(|(known, _)| *known < created) {
            newest.insert(name, (created, source));
        }
    }
    newest.into_values().map(|(_, source)| source).collect()
}

/// Проект, к которому относится файл. Запущенный узнаётся по меткам; ошибка —
/// файл принадлежит нескольким проектам или папка запущена из других файлов:
/// имя проекта у них было бы общим, и действие задело бы чужие контейнеры.
pub(crate) fn source_of_file(
    running: Vec<ComposeSource>,
    path: &str,
) -> Result<ComposeSource, String> {
    let fresh = ComposeSource::from_file(path)?;
    let mut owners = running
        .iter()
        .filter(|source| source.files.iter().any(|file| file == path));
    match (owners.next(), owners.next()) {
        (Some(owner), None) => return Ok(owner.clone()),
        (Some(_), Some(_)) => {
            return Err(format!(
                "Several running projects use {path}. Manage them from a terminal with their names."
            ))
        }
        _ => {}
    }
    match running
        .iter()
        .find(|source| source.directory == fresh.directory)
    {
        Some(other) => Err(format!(
            "The project of this folder is running from other files: {}",
            other.files.join(", ")
        )),
        None => Ok(fresh),
    }
}

/// Команда, которая читает журнал запущенного проекта. Программе, которая
/// знает проект по имени, файлы не нужны: журнал виден и у испорченного.
pub(crate) fn project_log_command(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    name: &str,
    args: &str,
) -> Result<String, String> {
    if !is_project_name(name) {
        return Err("Choose a valid Compose project".to_string());
    }
    let program = find_program(client, profile, store, false)?.ok_or(NO_COMPOSE)?;
    let source = if program.works_by_name() {
        ComposeSource::by_name(name)
    } else {
        let runtime = container_runtime::detect(client)?;
        running_sources(client, profile, store, &runtime)?
            .into_iter()
            .find(|source| source.name.as_deref() == Some(name))
            .ok_or_else(|| format!("The Compose project {name} is not running"))?
    };
    Ok(compose_command(program, &source, args))
}

/// Команда Compose, которая читает журнал проекта, к которому относится файл.
pub(crate) fn log_command(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    path: &str,
    args: &str,
) -> Result<String, String> {
    let runtime = container_runtime::detect(client)?;
    let source = source_of_file(running_sources(client, profile, store, &runtime)?, path)?;
    let program = find_program(client, profile, store, false)?.ok_or(NO_COMPOSE)?;
    Ok(compose_command(program, &source, args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Метки контейнера проекта с этими файлами.
    fn labels(files: &str) -> Value {
        json!({
            "com.docker.compose.project": "shop",
            "com.docker.compose.project.working_dir": "/srv/my shop",
            "com.docker.compose.project.config_files": files,
        })
    }

    /// Пути Docker полные, а docker-compose и podman-compose пишут их от папки.
    #[test]
    fn a_project_is_read_from_its_labels() {
        let whole = "/srv/my shop/compose.yml,/srv/my shop/compose.override.yml";
        for files in [
            whole,
            "compose.yml,compose.override.yml",
            "./compose.yml,./compose.override.yml",
        ] {
            let source = ComposeSource::from_labels(&labels(files)).unwrap();
            assert_eq!(source.files.join(","), whole, "{files}");
            assert_eq!(source.name.as_deref(), Some("shop"));
        }
        let mut named = labels(whole);
        named["com.docker.compose.project.environment_file"] = json!("/srv/my shop/prod.env");
        let source = ComposeSource::from_labels(&named).unwrap();
        assert_eq!(source.environment_files, ["/srv/my shop/prod.env"]);
        for (key, value) in [
            ("com.docker.compose.project", "-shop"),
            ("com.docker.compose.project", ""),
            ("com.docker.compose.project.working_dir", "srv"),
            ("com.docker.compose.project.config_files", ""),
            ("com.docker.compose.project.config_files", "/a\nb"),
        ] {
            let mut broken = labels(whole);
            broken[key] = json!(value);
            assert_eq!(
                ComposeSource::from_labels(&broken),
                None,
                "{key} = {value:?}"
            );
        }
    }

    /// Каждая программа получает имя, папку и все файлы; значения экранированы.
    #[test]
    fn a_command_names_every_file_of_the_project() {
        let source = ComposeSource {
            name: Some("shop".to_string()),
            directory: "/srv/it's".to_string(),
            files: vec![
                "/srv/it's/a b.yml".to_string(),
                "/srv/$(id).yml".to_string(),
            ],
            environment_files: vec!["/srv/prod.env".to_string()],
        };
        let directory = quote_shell("/srv/it's");
        let files = format!(
            "-f {} -f '/srv/$(id).yml' --env-file {}",
            quote_shell("/srv/it's/a b.yml"),
            quote_shell("/srv/prod.env")
        );
        let name = quote_shell("shop");
        for (program, expected) in [
            (
                ComposeProgram::Plugin,
                format!("docker compose -p {name} --project-directory {directory} {files} up -d"),
            ),
            (
                ComposeProgram::Standalone,
                format!("docker-compose -p {name} --project-directory {directory} {files} up -d"),
            ),
            (
                ComposeProgram::Podman,
                format!("cd -- {directory} && podman-compose -p {name} {files} up -d"),
            ),
        ] {
            assert_eq!(compose_command(program, &source, "up -d"), expected);
        }
        assert_eq!(
            compose_command(
                ComposeProgram::Plugin,
                &ComposeSource::by_name("shop"),
                "stop"
            ),
            format!(
                "cd -- {} && docker compose -p {name} stop",
                quote_shell("/")
            )
        );
    }

    /// Незапущенный проект идёт из своей папки; со стандартным именем файлы
    /// находит программа.
    #[test]
    fn a_new_project_starts_from_its_folder() {
        let command = |path| {
            compose_command(
                ComposeProgram::Plugin,
                &ComposeSource::from_file(path).unwrap(),
                "up -d",
            )
        };
        let folder = quote_shell("/srv/shop");
        assert_eq!(
            command("/srv/shop/compose.yml"),
            format!("cd -- {folder} && docker compose up -d")
        );
        assert_eq!(
            command("/srv/shop/my-compose.yml"),
            format!(
                "cd -- {folder} && docker compose -f {} up -d",
                quote_shell("/srv/shop/my-compose.yml")
            )
        );
        for path in ["", "compose.yml", "/srv/", "/srv/a\nb.yml"] {
            assert!(ComposeSource::from_file(path).is_err(), "{path:?}");
        }
    }

    /// Файл запущенного проекта ведёт к проекту целиком, соседний — никуда.
    #[test]
    fn a_neighbouring_file_is_not_another_project() {
        let states =
            |files: &str, created: &str| json!({ "Created": created, "Labels": labels(files) });
        let old = states("compose.yml", "2026-12-24T10:00:00Z");
        let new = states("compose.yml,extra.yml", "2026-12-24T11:00:00Z");
        for order in [[old.clone(), new.clone()], [new, old]] {
            let running = newest_sources(&order);
            assert_eq!(running.len(), 1);
            let found = source_of_file(running.clone(), "/srv/my shop/compose.yml").unwrap();
            assert_eq!(found.files.len(), 2);
            let error = source_of_file(running, "/srv/my shop/prod.yml").unwrap_err();
            assert!(error.contains("/srv/my shop/extra.yml"), "{error}");
        }
        let source = ComposeSource::from_labels(&labels("compose.yml")).unwrap();
        let staging = ComposeSource {
            name: Some("staging".to_string()),
            ..source.clone()
        };
        let twice = source_of_file(vec![source, staging], "/srv/my shop/compose.yml");
        assert!(twice.unwrap_err().contains("Several"));
        assert!(source_of_file(Vec::new(), "/srv/my shop/compose.yml")
            .unwrap()
            .files
            .is_empty());
    }
}
