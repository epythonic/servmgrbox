//! Проект, с которым идёт работа: из чего он собран, какой программой и с
//! какими правами. Всё выясняется до действия и ничего не меняет.

use super::profile::parse_config;
use super::projects::{read_project, read_projects, runtime_of, RunningProject};
use crate::compose::ComposeTarget;
use crate::compose_failure::{ComposeFailure, ComposeReason};
use crate::compose_target::{
    compose_command, find_program, is_project_name, ComposeProgram, ComposeSource,
};
use crate::models::ServerProfile;
use crate::ssh::Limits;
use crate::ssh::{
    command_error, is_permission_error, quote_shell, script_command, ContainerRuntime, ExecOutput,
    SshClient, COMMAND_TIMEOUT,
};
use crate::storage::Store;
use crate::sudo::run_as;
use crate::AppError;
use std::time::Duration;

/// Скрипт, который выясняет, видны ли файлы проекта; его проверяют и сценарии
/// в `scripts/access/`.
const PROBE_SCRIPT: &str = include_str!("../scripts/compose_probe.sh");
/// Код `PROBE_SCRIPT`: файла проекта нет, его имя в stdout.
const PROBE_NO_FILE: i32 = 43;
/// Код `PROBE_SCRIPT`: файл проекта закрыт для пользователя.
const PROBE_CLOSED_FILE: i32 = 44;
/// Предел вывода программы, который читается в память.
const OUTPUT_LIMIT_BYTES: usize = 4 * 1024 * 1024;

/// Сколько последних строк сообщения программы уходит в отказ: перед причиной
/// она печатает ход работы.
const DETAIL_LINES: usize = 40;

/// Сообщение программы для отказа: его конец, где стоит причина. Программы на
/// Python печатают перед ней путь по своему коду; он убран, причину без него
/// видно сразу.
pub(super) fn program_message(output: &ExecOutput) -> String {
    let message = command_error(output);
    let mut in_traceback = false;
    let lines = message
        .lines()
        .filter(|line| {
            if line.starts_with("Traceback (most recent call last)") {
                in_traceback = true;
                return false;
            }
            in_traceback &= line.starts_with(' ') || line.is_empty();
            !in_traceback
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return message;
    }
    lines[lines.len().saturating_sub(DETAIL_LINES)..].join("\n")
}

/// Имя, которое даст проекту программа: заданное в `.env`, а без него — имя
/// папки. Прописные буквы становятся строчными, лишние знаки выпадают.
fn default_name(environment: &str, directory: &str) -> String {
    let given = environment
        .lines()
        .next_back()
        .map(|line| line.trim().trim_matches(['"', '\'']))
        .filter(|name| !name.is_empty());
    given
        .unwrap_or_else(|| {
            directory
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
        })
        .to_lowercase()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || "_-".contains(*ch))
        .collect()
}

/// Соединение и среда контейнеров, с которыми идёт работа.
pub(super) struct Session<'a> {
    pub client: &'a mut SshClient,
    pub profile: &'a ServerProfile,
    pub store: &'a Store,
    pub runtime: ContainerRuntime,
}

/// Чем и как назвать проект программе.
#[derive(Debug, Clone)]
pub(super) struct Call {
    pub program: ComposeProgram,
    pub source: ComposeSource,
    pub as_root: bool,
}

/// Проект, файлы которого программа приняла.
#[derive(Debug, Clone)]
pub(super) struct Prepared {
    pub call: Call,
    /// Итоговая конфигурация: JSON или YAML, смотря что умеет программа. В ней
    /// есть значения переменных, поэтому дальше бэкенда она не идёт.
    pub config: String,
}

/// Проект, который назвал интерфейс.
#[derive(Debug, Clone)]
pub(super) struct Found {
    /// Как его назвать; `None` — метки не говорят, из чего он собран.
    source: Option<ComposeSource>,
    /// Файл, который назвал интерфейс, если проект ещё не запускали.
    path: Option<String>,
    /// Запущенный проект.
    pub running: Option<RunningProject>,
}

impl<'a> Session<'a> {
    /// Находит среду контейнеров на уже взятом соединении.
    pub(super) fn open(
        client: &'a mut SshClient,
        profile: &'a ServerProfile,
        store: &'a Store,
    ) -> Result<Self, AppError> {
        let runtime = runtime_of(client)?;
        Ok(Self {
            client,
            profile,
            store,
            runtime,
        })
    }

    /// Выполняет команду один раз с этими правами.
    pub(super) fn run(
        &mut self,
        as_root: bool,
        command: &str,
        idle: Duration,
    ) -> Result<ExecOutput, AppError> {
        self.client.check_cancelled()?;
        run_as(
            self.client,
            self.profile,
            self.store,
            as_root,
            command,
            Limits::of_output(OUTPUT_LIMIT_BYTES).with_silence(idle),
        )
    }

    /// Запущенный проект с этим именем.
    pub(super) fn project(&mut self, name: &str) -> Result<Option<RunningProject>, AppError> {
        read_project(self.client, self.profile, self.store, &self.runtime, name)
    }

    /// Запущенный проект из этой папки. Так узнаётся проект, который только что
    /// запустили по файлу: имя ему дала программа.
    pub(super) fn project_in(
        &mut self,
        directory: &str,
    ) -> Result<Option<RunningProject>, AppError> {
        let (projects, _) = read_projects(self.client, self.profile, self.store, &self.runtime)?;
        Ok(projects
            .into_iter()
            .find(|item| item.project.directory.as_deref() == Some(directory)))
    }

    /// Находит проект по ссылке из интерфейса. Файлы запущенного берутся из
    /// меток, а не из ссылки: после показа его могли запустить иначе.
    pub(super) fn find(&mut self, target: &ComposeTarget) -> Result<Found, AppError> {
        match target {
            ComposeTarget::Known { name } => {
                if !is_project_name(name) {
                    return Err(ComposeFailure::new(ComposeReason::InvalidInput, name).into());
                }
                let running = self.project(name)?.ok_or_else(|| {
                    AppError::from(ComposeFailure::new(ComposeReason::NotFound, name))
                })?;
                Ok(Found {
                    source: running.source.clone(),
                    path: None,
                    running: Some(running),
                })
            }
            ComposeTarget::File { path } => {
                let source = ComposeSource::from_file(path).map_err(|_| {
                    AppError::from(ComposeFailure::new(ComposeReason::InvalidInput, path))
                })?;
                if let Some(owner) = self.project_in(&source.directory)? {
                    let name = &owner.project.name;
                    return Err(ComposeFailure::new(ComposeReason::Occupied, name).into());
                }
                Ok(Found {
                    source: Some(source),
                    path: Some(path.clone()),
                    running: None,
                })
            }
        }
    }

    /// Программа Compose с этими правами; её отсутствие — отказ `NoCompose`.
    fn program(&mut self, as_root: bool) -> Result<ComposeProgram, AppError> {
        let runtime = ContainerRuntime {
            as_root,
            ..self.runtime.clone()
        };
        find_program(self.client, self.profile, self.store, &runtime)?
            .ok_or_else(|| ComposeFailure::new(ComposeReason::NoCompose, "").into())
    }

    /// Выясняет, нужен ли для проекта root, и проверяет его файлы.
    ///
    /// Файлы, которых пользователь не видит, находит скрипт. Но программа сама
    /// читает `env_file`, `.env` и включённые файлы, поэтому дальше
    /// спрашивается она. Если проба не удалась не из-за прав, действие
    /// запускать нельзя.
    pub(super) fn prepare(&mut self, found: &Found) -> Result<Prepared, AppError> {
        let source = found.source.clone().ok_or_else(|| {
            let name = found
                .running
                .as_ref()
                .map(|item| item.project.name.as_str());
            AppError::from(ComposeFailure::new(
                ComposeReason::NoFile,
                name.unwrap_or_default(),
            ))
        })?;
        let mut as_root = self.runtime.as_root || self.files_are_closed(&source, found)?;
        loop {
            let program = self.program(as_root)?;
            let config = match program {
                ComposeProgram::Plugin => "config --format json",
                ComposeProgram::Standalone | ComposeProgram::Podman => "config",
            };
            let command = compose_command(program, &source, config);
            let output = self.run(as_root, &command, COMMAND_TIMEOUT)?;
            if output.exit_code == 0 {
                if found.running.is_none() {
                    self.refuse_a_taken_name(as_root, &source, &output.stdout)?;
                }
                return Ok(Prepared {
                    call: Call {
                        program,
                        source,
                        as_root,
                    },
                    config: output.stdout,
                });
            }
            if as_root || !is_permission_error(&output) {
                let name = source.name.as_ref().unwrap_or(&source.directory);
                return Err(ComposeFailure::with_detail(
                    ComposeReason::InvalidFile,
                    name,
                    program_message(&output),
                )
                .into());
            }
            as_root = true;
        }
    }

    /// Отказывает новому проекту, имя которого уже носит запущенный из другой
    /// папки. Программа различает проекты только по имени и пересоздала бы его
    /// контейнеры по чужому файлу.
    fn refuse_a_taken_name(
        &mut self,
        as_root: bool,
        source: &ComposeSource,
        config: &str,
    ) -> Result<(), AppError> {
        let name = match parse_config(config).and_then(|(name, _)| name) {
            Some(name) => name,
            // docker-compose и podman-compose имени не печатают: они берут его
            // из `.env` или у папки.
            None => {
                let path = format!("{}/.env", source.directory.trim_end_matches('/'));
                let command = format!(
                    "sed -n 's/^COMPOSE_PROJECT_NAME=//p' -- {}",
                    quote_shell(&path)
                );
                let output = self.run(as_root, &command, COMMAND_TIMEOUT)?;
                default_name(&output.stdout, &source.directory)
            }
        };
        match self.project(&name)? {
            Some(_) => Err(ComposeFailure::new(ComposeReason::Occupied, &name).into()),
            None => Ok(()),
        }
    }

    /// Закрыт ли для пользователя хоть один файл проекта. Отсутствие файла —
    /// отказ `NoFile`; root для этого вывода не нужен.
    fn files_are_closed(
        &mut self,
        source: &ComposeSource,
        found: &Found,
    ) -> Result<bool, AppError> {
        let named = source.files.iter().chain(&source.environment_files);
        let mut files = named.map(String::as_str).collect::<Vec<_>>();
        files.extend(found.path.as_deref().filter(|_| source.files.is_empty()));
        let output = self
            .client
            .exec_with_input(&script_command(&files), Some(PROBE_SCRIPT.as_bytes()))?;
        match output.exit_code {
            0 => Ok(false),
            PROBE_CLOSED_FILE => Ok(true),
            PROBE_NO_FILE => {
                Err(ComposeFailure::new(ComposeReason::NoFile, output.stdout.trim()).into())
            }
            _ => Err(command_error(&output).into()),
        }
    }

    /// Как назвать запущенный проект одним именем, без файлов. Так его можно
    /// остановить, запустить и удалить, даже если файл испорчен или исчез.
    /// `None` — программа этого не умеет.
    pub(super) fn by_name(&mut self, name: &str) -> Result<Option<Call>, AppError> {
        let as_root = self.runtime.as_root;
        let program = self.program(as_root)?;
        Ok(program.works_by_name().then(|| Call {
            program,
            source: ComposeSource::by_name(name),
            as_root,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Имя берётся так же, как это делают программы, которые его не печатают.
    #[test]
    fn a_project_is_named_by_its_environment_or_folder() {
        for (environment, directory, name) in [
            ("", "/srv/My.Shop 2/", "myshop2"),
            ("shop\n", "/srv/app", "shop"),
            ("old\n\"new-one\"\r\n", "/srv/app", "new-one"),
            ("\n", "/srv/app", "app"),
        ] {
            assert_eq!(default_name(environment, directory), name);
        }
    }

    /// Причина остаётся целиком, путь по коду программы и начало длинного
    /// вывода — нет.
    #[test]
    fn the_reason_is_kept_and_the_way_to_it_is_not() {
        let message = |stderr: String| {
            program_message(&ExecOutput {
                stdout: String::new(),
                stderr,
                exit_code: 1,
                truncated: false,
            })
        };
        let python = "Traceback (most recent call last):\n  File \"/usr/bin/podman-compose\", line 6\n    sys.exit(main())\n             ~~~~^^\nyaml.parser.ParserError: while parsing a flow node\n  in \"/srv/shop/compose.yml\", line 3";
        assert_eq!(
            message(python.to_string()),
            "yaml.parser.ParserError: while parsing a flow node\n  in \"/srv/shop/compose.yml\", line 3"
        );
        assert_eq!(
            message("yaml: line 3: bad\n  indent".to_string()),
            "yaml: line 3: bad\n  indent"
        );
        // Причины после пути нет: показано всё, что есть.
        let only = "Traceback (most recent call last):\n  File \"x\"";
        assert_eq!(message(only.to_string()), only);
        let long = (0..100).map(|line| line.to_string()).collect::<Vec<_>>();
        assert!(message(long.join("\n")).starts_with("60\n"));
    }
}
