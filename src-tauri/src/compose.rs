//! Проекты Docker Compose: поиск, действия и журналы.
//!
//! Нужен ли root, выясняется до действия, и действие запускается не больше
//! одного раза (`docs/AUDIT.md`, пункт 1.9).

pub mod actions;
pub mod files;
pub mod profile;
pub mod projects;
mod session;

use crate::compose_target::{
    compose_command, find_program, log_command, running_sources, source_of_file, ComposeProgram,
    ComposeSource, NO_COMPOSE,
};
use crate::container_runtime::{self, docker_since_shell_argument, find_shell};
use crate::models::ScannedProject;
use crate::models::ServerProfile;
use crate::ssh::{
    bounded_output, command_error, is_permission_error, posix_script_command, quote_shell,
    with_client, with_long_work_client, ExecOutput, SshClient, COMMAND_TIMEOUT,
    LONG_COMMAND_TIMEOUT, MAX_LOG_OUTPUT_BYTES,
};
use crate::storage::Store;
use crate::sudo::run_as;
use serde_json::Value;
use std::time::Duration;

const COMPOSE_MODE_MARKER: &str = "__SERVMGRBOX_COMPOSE_MODE__";
const COMPOSE_PROJECT_MARKER: &str = "__SERVMGRBOX_COMPOSE_PROJECT__";
const COMPOSE_SERVICES_MARKER: &str = "__SERVMGRBOX_COMPOSE_SERVICES__";
const COMPOSE_CONFIG_MARKER: &str = "__SERVMGRBOX_COMPOSE_CONFIG__";
const COMPOSE_RUNNING_MARKER: &str = "__SERVMGRBOX_COMPOSE_RUNNING__";
const COMPOSE_SCAN_OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
/// Таймаут простоя для обхода проектов Compose. Общий срок самого скрипта —
/// 120 секунд, и это значение должно быть больше, чтобы зависший обход
/// завершал срок скрипта, а не таймер простоя SSH.
const COMPOSE_SCAN_IDLE_TIMEOUT: Duration = Duration::from_secs(150);

/// Скрипт обхода проектов.
const COMPOSE_SCAN_SCRIPT: &str = include_str!("scripts/compose_scan.sh");
/// Скрипт, который выясняет, видны ли файлы проекта; его проверяют и сценарии
/// в `scripts/access/`.
const COMPOSE_PROBE_SCRIPT: &str = include_str!("scripts/compose_probe.sh");
/// Код `COMPOSE_PROBE_SCRIPT`: файла проекта нет.
const PROBE_NO_FILE: i32 = 43;
/// Код `COMPOSE_PROBE_SCRIPT`: файл проекта закрыт для пользователя.
const PROBE_CLOSED_FILE: i32 = 44;

/// Находит проекты Compose в домашнем каталоге, `/opt`, `/srv` и `/var/www`.
pub fn compose_projects(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<ScannedProject>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        // У скрипта свой общий срок в 120 секунд и ограничения на каждый
        // проект, поэтому таймаут простоя должен быть заметно больше: иначе
        // пауза в выводе оборвёт обход раньше, чем он закончится.
        let output = client.exec_posix_script_bounded_with_timeout(
            COMPOSE_SCAN_SCRIPT,
            &[],
            COMPOSE_SCAN_OUTPUT_LIMIT,
            COMPOSE_SCAN_IDLE_TIMEOUT,
        )?;
        Ok(parse_compose_scan(&output))
    })
}

/// Действие над проектом Compose.
pub struct ComposeRequest<'a> {
    /// Файл проекта на сервере.
    pub path: &'a str,
    pub action: &'a str,
    pub service: Option<&'a str>,
    /// Команда для `exec` или `служба=число` для `scale`.
    pub command: Option<&'a str>,
    /// Сколько строк журнала показать.
    pub lines: Option<u32>,
    /// С какого времени показать журнал.
    pub since: Option<&'a str>,
}

/// Выполняет действие Compose и возвращает его вывод.
pub fn compose_action(
    store: &Store,
    server_id: &str,
    request: &ComposeRequest<'_>,
    operation_id: Option<&str>,
) -> Result<String, String> {
    if request.path.trim().is_empty() || request.path.contains('\n') {
        return Err("Choose a valid Compose file".to_string());
    }
    if let Some(service) = request.service {
        validate_simple_name(service, "service")?;
    }
    // Журнал — чтение, и ждать за сборкой или передачей файла ему незачем.
    // Остальное меняет проект и может идти минутами: для этого у сервера
    // отдельное соединение.
    if request.action == "logs" {
        with_client(store, server_id, operation_id, |client, profile| {
            compose_logs(client, profile, store, request)
        })
    } else {
        with_long_work_client(store, server_id, operation_id, |client, profile| {
            change_compose(client, profile, store, request)
        })
    }
}

/// Читает журнал проекта: сначала от пользователя соединения, при отказе — от
/// root. Повтор допустим, потому что команда только читает.
fn compose_logs(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &ComposeRequest<'_>,
) -> Result<String, String> {
    let mut args = format!(
        "logs --tail {}",
        request.lines.unwrap_or(300).clamp(1, 5000)
    );
    if let Some(since) = docker_since_shell_argument(request.since)? {
        args.push_str(&format!(" --since {since}"));
    }
    args.push_str(&format!(
        " {}",
        request.service.map(quote_shell).unwrap_or_default()
    ));
    let command = log_command(client, profile, store, request.path, &args)?;
    let mut read = |as_root| {
        run_as(
            client,
            profile,
            store,
            as_root,
            &command,
            Some(MAX_LOG_OUTPUT_BYTES),
            COMMAND_TIMEOUT,
        )
    };
    let mut output = read(false)?;
    if output.exit_code != 0 && is_permission_error(&output) {
        output = read(true)?;
    }
    if output.exit_code == 0 {
        Ok(bounded_output(output.stdout))
    } else {
        Err(command_error(&output))
    }
}

/// Проект, программа для него и права, с которыми пойдёт действие.
struct Prepared {
    source: ComposeSource,
    program: ComposeProgram,
    as_root: bool,
}

/// Выясняет, из чего собран проект и нужен ли для него root, ничего не меняя.
///
/// Файлы, которых пользователь не видит, находит скрипт. Но Compose сам читает
/// `env_file` и включённые файлы, поэтому спрашивается и он: `config` и `ps`.
/// Если проба не удалась не из-за прав, действие запускать нельзя.
fn prepare(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    path: &str,
) -> Result<Prepared, String> {
    let runtime = container_runtime::detect(client)?;
    let source = source_of_file(running_sources(client, profile, store, &runtime)?, path)?;
    let mut files = source.files.iter().map(String::as_str).collect::<Vec<_>>();
    if files.is_empty() {
        files.push(path);
    }
    let output = client.exec_with_input(
        &posix_script_command("env LC_ALL=C sh -s", &files),
        Some(COMPOSE_PROBE_SCRIPT.as_bytes()),
    )?;
    let mut as_root = match output.exit_code {
        0 => runtime.as_root,
        PROBE_CLOSED_FILE => true,
        PROBE_NO_FILE => {
            return Err(format!(
                "There is no Compose file {} on the server",
                output.stdout.trim()
            ))
        }
        _ => return Err(command_error(&output)),
    };
    loop {
        let program = find_program(client, profile, store, as_root)?.ok_or(NO_COMPOSE)?;
        let ask = |arguments| {
            format!(
                "{{ {}; }} >/dev/null",
                compose_command(program, &source, arguments)
            )
        };
        let probe = run_as(
            client,
            profile,
            store,
            as_root,
            &format!("{} && {}", ask("config"), ask("ps")),
            None,
            COMMAND_TIMEOUT,
        )?;
        if probe.exit_code == 0 {
            return Ok(Prepared {
                source,
                program,
                as_root,
            });
        }
        if as_root || !is_permission_error(&probe) {
            return Err(command_error(&probe));
        }
        as_root = true;
    }
}

/// Выполняет изменяющее действие Compose. Права выясняются заранее, а само
/// действие запускается не больше одного раза.
fn change_compose(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &ComposeRequest<'_>,
) -> Result<String, String> {
    let service = request.service.map(quote_shell);
    let command = request.command.filter(|value| !value.trim().is_empty());
    let simple = match request.action {
        "up" => Some("up -d".to_string()),
        "down" => Some("down".to_string()),
        "restart" => Some(format!("restart {}", service.clone().unwrap_or_default())),
        "pull" => Some("pull".to_string()),
        "rebuild" => Some("up -d --build".to_string()),
        "scale" => Some(format!(
            "up -d --no-deps {}",
            scale_arguments(command.unwrap_or_default())?
        )),
        "exec" => None,
        _ => return Err("Unsupported Compose action".to_string()),
    };
    let Prepared {
        source,
        program,
        as_root,
    } = prepare(client, profile, store, request.path)?;
    let mut run = |args: &str, idle| -> Result<ExecOutput, String> {
        run_as(
            client,
            profile,
            store,
            as_root,
            &compose_command(program, &source, args),
            None,
            idle,
        )
    };
    let args = match simple {
        Some(args) => args,
        None => {
            let service = service.ok_or_else(|| "Choose a Compose service".to_string())?;
            let command = command.ok_or_else(|| "Enter a command".to_string())?;
            let running = run(&format!("ps -q {service}"), COMMAND_TIMEOUT)?;
            if running.exit_code != 0 {
                return Err(command_error(&running));
            }
            if running.stdout.trim().is_empty() {
                return Err(format!(
                    "Start {} before running a command.",
                    request.service.unwrap_or_default()
                ));
            }
            let shell = find_shell(|shell| {
                run(
                    &format!("exec -T {service} {} -c exit", quote_shell(shell)),
                    COMMAND_TIMEOUT,
                )
            })?;
            format!(
                "exec -T {service} {} -c {}",
                quote_shell(shell),
                quote_shell(command)
            )
        }
    };
    // Пересборка, загрузка образов и up/down могут молчать минутами.
    let output = run(&args, LONG_COMMAND_TIMEOUT)?;
    if output.exit_code == 0 {
        Ok(format!("{}{}", output.stdout, output.stderr))
    } else {
        Err(command_error(&output))
    }
}

/// Параметры `up` для числа копий одной службы из записи `служба=число`. Имя
/// службы стоит и в конце: без него запустились бы все остальные.
fn scale_arguments(value: &str) -> Result<String, String> {
    let (service, _) = value
        .split_once('=')
        .filter(|(_, count)| count.parse::<u32>().is_ok())
        .ok_or("Enter scale as service=count")?;
    validate_simple_name(service, "service")?;
    Ok(format!(
        "--scale {} {}",
        quote_shell(value),
        quote_shell(service)
    ))
}

/// Проверяет имя службы Compose.
fn validate_simple_name(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || !value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_.-".contains(ch))
    {
        Err(format!("Invalid {label} name"))
    } else {
        Ok(())
    }
}

/// Значение после маркера и табуляции, если строка с него начинается.
fn marker_value<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    line.strip_prefix(marker)?.strip_prefix('\t')
}

/// Раздел вывода обхода, к которому относится строка.
#[derive(Clone, Copy, PartialEq)]
enum ComposeScanSection {
    Services,
    Config,
    Running,
}

/// Разбирает вывод обхода в список проектов.
fn parse_compose_scan(text: &str) -> Vec<ScannedProject> {
    let mut lines = text.lines();
    let mode = lines
        .next()
        .and_then(|line| marker_value(line, COMPOSE_MODE_MARKER))
        .map(str::trim);
    let services_mode = mode == Some("services");
    let states_mode = mode == Some("states");
    if !services_mode && !states_mode {
        return Vec::new();
    }
    // Каждая запись: (путь, [службы, конфигурация, запущенные]).
    let mut records: Vec<(String, [String; 3])> = Vec::new();
    let mut section: Option<ComposeScanSection> = None;
    for line in lines {
        if let Some(path) = marker_value(line, COMPOSE_PROJECT_MARKER) {
            records.push((path.to_string(), Default::default()));
            section = None;
        } else if line == COMPOSE_SERVICES_MARKER && !records.is_empty() {
            section = Some(ComposeScanSection::Services);
        } else if line == COMPOSE_CONFIG_MARKER && !records.is_empty() {
            section = Some(ComposeScanSection::Config);
        } else if line == COMPOSE_RUNNING_MARKER && !records.is_empty() {
            section = Some(ComposeScanSection::Running);
        } else if let Some((_, sections)) = records.last_mut() {
            let target = match section {
                Some(ComposeScanSection::Services) => &mut sections[0],
                Some(ComposeScanSection::Config) => &mut sections[1],
                Some(ComposeScanSection::Running) => &mut sections[2],
                None => continue,
            };
            target.push_str(line);
            target.push('\n');
        }
    }
    let mut projects = Vec::new();
    for (path, sections) in records {
        let [services_text, config, running_text] = sections;
        let services = services_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        if services.is_empty() {
            continue;
        }
        let (topology, environment) = compose_metadata(&config);
        let running = if services_mode {
            running_text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .count()
        } else {
            running_text
                .lines()
                .map(str::trim)
                .filter(|line| line.eq_ignore_ascii_case("running"))
                .count()
        };
        let name = std::path::Path::new(&path)
            .parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("compose")
            .to_string();
        projects.push(ScannedProject {
            name,
            path,
            services,
            running,
            topology,
            environment,
        });
    }
    projects
}

/// Достаёт из конфигурации проекта службы и связи между ними.
fn compose_metadata(text: &str) -> (Vec<String>, Vec<String>) {
    let value =
        serde_json::from_str::<Value>(text).or_else(|_| serde_yaml::from_str::<Value>(text));
    let Ok(value) = value else {
        return (vec![], vec![]);
    };
    let Some(services) = value.get("services").and_then(|value| value.as_object()) else {
        return (vec![], vec![]);
    };
    let mut topology = Vec::new();
    let mut environment = Vec::new();
    for (name, service) in services {
        if let Some(dependencies) = service.get("depends_on") {
            if let Some(items) = dependencies.as_object() {
                topology.extend(
                    items
                        .keys()
                        .map(|dependency| format!("{name} → {dependency}")),
                );
            }
            if let Some(items) = dependencies.as_array() {
                topology.extend(
                    items
                        .iter()
                        .filter_map(|dependency| dependency.as_str())
                        .map(|dependency| format!("{name} → {dependency}")),
                );
            }
        }
        if let Some(values) = service.get("environment") {
            if let Some(items) = values.as_object() {
                environment.extend(items.keys().map(|key| format!("{name}: {key}")));
            }
            if let Some(items) = values.as_array() {
                environment.extend(
                    items
                        .iter()
                        .filter_map(|entry| entry.as_str())
                        .map(|entry| {
                            format!("{name}: {}", entry.split('=').next().unwrap_or(entry))
                        }),
                );
            }
        }
    }
    topology.sort();
    topology.dedup();
    environment.sort();
    environment.dedup();
    (topology, environment)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Число копий относится к одной службе, и чужой параметр не проходит.
    #[test]
    fn a_scale_names_one_service() {
        assert_eq!(
            scale_arguments("web=2"),
            Ok(format!(
                "--scale {} {}",
                quote_shell("web=2"),
                quote_shell("web")
            ))
        );
        for value in ["", "web", "web=", "web=-1", "web=x", "a b=2", "=2"] {
            assert!(scale_arguments(value).is_err(), "{value}");
        }
    }
}

/// Сквозные тесты Compose: на `sbx-alpine-fw` с подставным Docker и на
/// `sbx-docker` с настоящим; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::compose_failure::{ComposeFailure, ComposeReason};
    use crate::container_runtime::live_tests::FakeDocker;
    use crate::models::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::ssh::live_tests::docker_server;
    use crate::sudo::live_tests::{LiveAccount, PASSWORD};

    const FILE: &str = "/tmp/fake-docker/compose.yml";

    /// Команда службе выполняется один раз и с нужными правами: их требует
    /// закрытая служба или закрытый файл проекта.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_compose_action_runs_only_once() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        let request = |action, command| ComposeRequest {
            path: FILE,
            action,
            service: Some("web"),
            command,
            lines: None,
            since: None,
        };
        for (mode, file_mode, user, runs_as) in [
            ("open", "644", "fwpass", "fwpass"),
            ("closed", "644", "fwadmin", "root"),
            ("closed", "644", "fwpass", "root"),
            ("open", "600", "fwpass", "root"),
        ] {
            docker.mode(mode);
            sh(
                &mut docker.root,
                &format!("echo services: > {FILE}; chmod {file_mode} {FILE}"),
            );
            let mut live = LiveAccount::connect(user, PASSWORD);
            for (action, command, call) in [
                ("exec", Some("write"), "exec -T web /bin/sh -c write"),
                ("up", None, "up -d"),
            ] {
                let error = change_compose(
                    &mut live.client,
                    &live.profile,
                    &live.store,
                    &request(action, command),
                )
                .unwrap_err();
                assert_eq!(error, "sh: /data: Permission denied", "{mode} {user}");
                assert_eq!(docker.calls(call), [format!("{runs_as} compose {call}")]);
            }
        }

        // Файла нет: sudo не нужен, и об этом говорится прямо.
        sh(&mut docker.root, &format!("rm {FILE}"));
        let mut live = LiveAccount::connect("fwpass", "not-the-password");
        let error = change_compose(
            &mut live.client,
            &live.profile,
            &live.store,
            &request("up", None),
        )
        .unwrap_err();
        assert!(error.contains("no Compose file"), "{error}");
        assert!(docker.calls(" up ").is_empty());

        // Служба не отвечает: действие не запускается.
        docker.mode("stopped");
        sh(
            &mut docker.root,
            &format!("echo services: > {FILE}; chmod 644 {FILE}"),
        );
        let mut live = LiveAccount::connect("fwadmin", PASSWORD);
        let error = change_compose(
            &mut live.client,
            &live.profile,
            &live.store,
            &request("up", None),
        )
        .unwrap_err();
        assert!(error.contains("failed to connect"), "{error}");
        assert!(docker.calls(" up ").is_empty());
    }

    /// Действие не теряет настройки из дополнительного файла, соседний файл не
    /// выдаёт себя за проект, а число копий одной службы не трогает остальные.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_keeps_every_file_of_a_project() {
        let Some((live, id, _turn)) = docker_server() else {
            return;
        };
        let on = |command: &str| {
            with_client(&live.store, &id, None, |client, _| client.exec_ok(command))
                .unwrap()
                .trim()
                .to_string()
        };
        let act = |file: &str, action, command| {
            let path = format!("/srv/sbx-shop/{file}");
            let request = ComposeRequest {
                path: &path,
                action,
                service: None,
                command,
                lines: None,
                since: None,
            };
            compose_action(&live.store, &id, &request, None)
        };
        on("mkdir -p /srv/sbx-shop; cd /srv/sbx-shop; printf 'services:\n  web:\n    image: alpine:3\n    command: sleep 600\n  side:\n    image: alpine:3\n    command: sleep 600\n' > compose.yml; printf 'services:\n  web:\n    environment:\n      KEPT: \"1\"\n' > compose.override.yml; cp compose.yml prod-compose.yml");
        let web = "docker inspect sbx-shop-web-1 --format '{{.Id}} {{.Config.Env}}'";
        // Первый запуск — из папки, и дополнительный файл уже прочитан.
        act("compose.yml", "up", None).unwrap();
        let first = on(web);
        assert!(first.contains("KEPT=1"), "{first}");
        act("compose.yml", "up", None).unwrap();
        assert_eq!(on(web), first, "nothing changed, nothing is recreated");

        let refused = act("prod-compose.yml", "down", None).unwrap_err();
        assert!(refused.contains("running from other files"), "{refused}");
        assert_eq!(on(web), first);
        let projects = compose_projects(&live.store, &id, None).unwrap();
        let ours = projects.iter().filter(|item| item.name == "sbx-shop");
        assert_eq!(ours.count(), 1);

        on("docker stop -t 0 sbx-shop-side-1");
        act("compose.yml", "scale", Some("web=2")).unwrap();
        assert_eq!(
            on("docker ps --format '{{.Names}}' | sort | paste -s -d ' ' -"),
            "sbx-shop-web-1 sbx-shop-web-2"
        );
        act("compose.yml", "down", None).unwrap();
        assert_eq!(on("docker ps -aq; rm -r /srv/sbx-shop"), "");
    }

    /// Папка проекта на `sbx-docker` и проект, с которым работает тест.
    struct Shop {
        live: crate::ssh::live_tests::Live,
        id: String,
        _turn: std::sync::MutexGuard<'static, ()>,
    }

    impl Shop {
        /// Чистый сервер с пустой папкой `/srv/sbx-shop`; `None` — сервера нет.
        fn open() -> Option<Self> {
            let (live, id, turn) = docker_server()?;
            let shop = Self {
                live,
                id,
                _turn: turn,
            };
            shop.on("rm -rf /srv/sbx-shop /data/sbx-far; mkdir -p /srv/sbx-shop /data/sbx-far");
            Some(shop)
        }

        /// Выполняет команду на сервере и возвращает её вывод.
        fn on(&self, command: &str) -> String {
            with_client(&self.live.store, &self.id, None, |client, _| {
                client.exec_ok(command)
            })
            .unwrap()
            .trim()
            .to_string()
        }

        /// Пишет файл в папку проекта.
        fn write(&self, file: &str, text: &str) {
            self.on(&format!(
                "printf %s {} > {}",
                quote_shell(text),
                quote_shell(&format!("/srv/sbx-shop/{file}"))
            ));
        }

        /// Запущенные проекты.
        fn list(&self) -> Vec<ComposeProject> {
            projects::list_projects(&self.live.store, &self.id, None)
                .unwrap()
                .projects
        }

        /// Сведения о проекте.
        fn read(&self, target: &ComposeTarget) -> Result<ComposeProfile, ComposeFailure> {
            profile::read_profile(&self.live.store, &self.id, target, None).map_err(refusal)
        }

        /// Действие с проектом или службой.
        fn act(
            &self,
            target: &ComposeTarget,
            action: ComposeAction,
            service: Option<&str>,
            change: impl Fn(&mut ComposeActionRequest),
        ) -> Result<ComposeOutcome, ComposeFailure> {
            let mut request = ComposeActionRequest {
                target: target.clone(),
                action,
                service: service.map(str::to_string),
                replicas: None,
                agreed: Vec::new(),
            };
            change(&mut request);
            actions::run_action(&self.live.store, &self.id, &request, None).map_err(refusal)
        }
    }

    impl Drop for Shop {
        /// Убирает папки проекта; контейнеры уберёт следующий тест.
        fn drop(&mut self) {
            let _ = with_client(&self.live.store, &self.id, None, |client, _| {
                client.exec("rm -rf /srv/sbx-shop /data/sbx-far")
            });
        }
    }

    /// Отказ с кодом.
    fn refusal(error: String) -> ComposeFailure {
        ComposeFailure::parse(&error).unwrap_or_else(|| panic!("{error}"))
    }

    /// Запущенный проект с этим именем.
    fn known(name: &str) -> ComposeTarget {
        ComposeTarget::Known {
            name: name.to_string(),
        }
    }

    /// Состояния служб одной строкой: `db=exited(3) web=running,running`.
    fn states(project: &ComposeProject) -> String {
        let services = project.services.iter().map(|service| {
            let copies = service.containers.iter().map(|item| {
                let state = format!("{:?}", item.state).to_lowercase();
                item.exit_code
                    .map_or(state.clone(), |code| format!("{state}({code})"))
            });
            format!("{}={}", service.name, copies.collect::<Vec<_>>().join(","))
        });
        services.collect::<Vec<_>>().join(" ")
    }

    /// Проект после удавшегося действия.
    fn present(outcome: Result<ComposeOutcome, ComposeFailure>) -> ComposeProject {
        match outcome {
            Ok(ComposeOutcome::Present { project }) => *project,
            other => panic!("{other:?}"),
        }
    }

    const WEB: &str = "  web:\n    image: alpine:3\n    command: sh -c 'echo from-web; exec sleep 600'\n    stop_grace_period: 0s\n";
    const DB: &str = "  db:\n    image: alpine:3\n    command: sh -c 'echo from-db; exit 3'\n";

    /// Проект узнаётся по контейнерам: под другим именем, в необычном месте и
    /// без разовых запусков. Первый запуск учитывает файлы из `.env`.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_projects_are_found_by_their_containers() {
        let Some(shop) = Shop::open() else { return };
        shop.write("compose.yml", &format!("services:\n{WEB}"));
        shop.write("extra.yml", &format!("services:\n{DB}"));
        shop.write(".env", "COMPOSE_FILE=compose.yml:extra.yml\n");
        let search = files::find_files(&shop.live.store, &shop.id, None).unwrap();
        let folder = search
            .folders
            .iter()
            .find(|folder| folder.directory == "/srv/sbx-shop")
            .unwrap();
        assert!(!search.truncated && folder.others.is_empty());
        let file = ComposeTarget::File {
            path: folder.path.clone(),
        };
        let before = shop.read(&file).unwrap();
        assert_eq!(before.changes.created, ["db", "web"]);
        assert_eq!(before.name.as_deref(), Some("sbx-shop"));
        let started = present(shop.act(&file, ComposeAction::Up, None, |_| {}));
        assert_eq!(states(&started), "db=exited(3) web=running");
        assert_eq!(
            started.files,
            ["/srv/sbx-shop/compose.yml", "/srv/sbx-shop/extra.yml"]
        );
        let twice = shop
            .act(&file, ComposeAction::Up, None, |_| {})
            .unwrap_err();
        assert_eq!(
            (twice.reason, twice.target.as_str()),
            (ComposeReason::Occupied, "sbx-shop")
        );

        shop.on(&format!("cd /data/sbx-far; printf %s {} > compose.yml; docker compose -p staging up -d; docker compose -p staging run -d web sleep 600", quote_shell(&format!("services:\n{WEB}"))));
        let staging = shop
            .list()
            .into_iter()
            .find(|project| project.name == "staging")
            .unwrap();
        assert_eq!(staging.directory.as_deref(), Some("/data/sbx-far"));
        assert_eq!(states(&staging), "web=running");
        let request = serde_json::from_value(
            serde_json::json!({ "source": "compose", "composeProject": "sbx-shop", "lines": 50 }),
        )
        .unwrap();
        let logs = crate::logs::logs(&shop.live.store, &shop.id, &request, None).unwrap();
        assert!(
            logs.contains("from-web") && logs.contains("from-db"),
            "{logs}"
        );
    }

    /// Изменения названы до применения и сверяются ещё раз при выполнении.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_changes_are_told_beforehand() {
        let Some(shop) = Shop::open() else { return };
        let file = |web: &str, more: &str| {
            shop.write(
                "compose.yml",
                &format!("services:\n{WEB}    environment:\n      SECRET: {web}\n  own:\n    image: sbx-own:1\n    command: sleep 600\n    stop_grace_period: 0s\n{more}"),
            );
        };
        shop.on("docker tag alpine:3 sbx-own:1");
        file("hunter2", "");
        shop.on("cd /srv/sbx-shop && docker compose up -d");
        let target = known("sbx-shop");
        let same = shop.read(&target).unwrap();
        assert!(same.changes.predictable);
        assert_eq!(
            same.changes,
            ComposeChanges {
                predictable: true,
                ..ComposeChanges::default()
            }
        );
        let web = same
            .services
            .iter()
            .find(|item| item.name == "web")
            .unwrap();
        assert_eq!(web.environment, ["SECRET"]);
        assert!(!format!("{same:?}").contains("hunter2"));

        // Другие настройки у одной службы и новая служба.
        file("changed", DB);
        let changes = shop.read(&target).unwrap().changes;
        assert_eq!(changes.recreated, ["web"]);
        assert_eq!(changes.created, ["db"]);
        let id = shop.on("docker inspect -f '{{.Id}}' sbx-shop-web-1");
        let refused = shop
            .act(&target, ComposeAction::Up, None, |_| {})
            .unwrap_err();
        assert_eq!(refused.reason, ComposeReason::Changed);
        assert_eq!(refused.changes.unwrap().recreated, ["web"]);
        assert_eq!(shop.on("docker inspect -f '{{.Id}}' sbx-shop-web-1"), id);

        // Новый образ под прежним именем.
        shop.on("printf 'FROM alpine:3\nLABEL v=2\n' | docker build -q -t sbx-own:1 -");
        let changes = shop.read(&target).unwrap().changes;
        assert_eq!(changes.recreated, ["own", "web"]);
        let agreed = |request: &mut ComposeActionRequest| {
            request.agreed = vec!["own".to_string(), "web".to_string()];
        };
        let after = present(shop.act(&target, ComposeAction::Up, None, agreed));
        assert_eq!(states(&after), "db=exited(3) own=running web=running");
        let changes = shop.read(&target).unwrap().changes;
        assert!(changes.recreated.is_empty(), "{changes:?}");
    }

    /// Действие с одной службой не задевает остальные, а удаление проекта
    /// оставляет тома.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_services_are_managed_apart() {
        let Some(shop) = Shop::open() else { return };
        shop.write(
            "compose.yml",
            &format!("services:\n{WEB}    depends_on: [side]\n    volumes: ['data:/data']\n  side:\n    image: alpine:3\n    command: sleep 600\n    stop_grace_period: 0s\nvolumes:\n  data: {{}}\n"),
        );
        shop.on("cd /srv/sbx-shop && docker compose up -d");
        let target = known("sbx-shop");
        let act = |action, service: Option<&str>| shop.act(&target, action, service, |_| {});
        let stopped = present(act(ComposeAction::Stop, None));
        assert_eq!(states(&stopped), "side=exited(137) web=exited(137)");
        // Сам Compose запустил бы вместе с `web` и `side`.
        let web = present(act(ComposeAction::Start, Some("web")));
        assert_eq!(states(&web), "side=exited(137) web=running");
        let two = shop.act(&target, ComposeAction::Scale, Some("web"), |request| {
            request.replicas = Some(2);
        });
        assert_eq!(
            states(&present(two)),
            "side=exited(137) web=running,running"
        );
        assert_eq!(shop.read(&target).unwrap().changes.reduced, ["web"]);
        let reduced = act(ComposeAction::Up, None).unwrap_err();
        assert_eq!(reduced.reason, ComposeReason::Changed);
        let restarted = present(act(ComposeAction::Restart, Some("web")));
        assert_eq!(states(&restarted), "side=exited(137) web=running,running");
        let gone = act(ComposeAction::Stop, Some("nobody")).unwrap_err();
        assert_eq!(gone.reason, ComposeReason::NotFound);
        assert_eq!(act(ComposeAction::Down, None), Ok(ComposeOutcome::Gone));
        assert_eq!(shop.on("docker volume ls -q"), "sbx-shop_data");
        let gone = act(ComposeAction::Stop, None).unwrap_err();
        assert_eq!(gone.reason, ComposeReason::NotFound);
    }

    /// Проект с испорченным или исчезнувшим файлом виден, причина названа, и
    /// остановить его можно; неудачная сборка показывает своё сообщение.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_broken_projects_stay_manageable() {
        let Some(shop) = Shop::open() else { return };
        shop.write("compose.yml", &format!("services:\n{WEB}"));
        shop.on("cd /srv/sbx-shop && docker compose up -d");
        let target = known("sbx-shop");
        shop.write("compose.yml", "services:\n  web:\n    image: [\n");
        let broken = shop.read(&target).unwrap_err();
        assert_eq!(broken.reason, ComposeReason::InvalidFile);
        assert!(broken.detail.contains("yaml"), "{}", broken.detail);
        let up = shop.act(&target, ComposeAction::Up, None, |_| {});
        assert_eq!(up.unwrap_err().reason, ComposeReason::InvalidFile);
        let stopped = present(shop.act(&target, ComposeAction::Stop, None, |_| {}));
        assert_eq!(states(&stopped), "web=exited(137)");

        shop.on("rm /srv/sbx-shop/compose.yml");
        let missing = shop.read(&target).unwrap_err();
        assert_eq!(
            (missing.reason, missing.target.as_str()),
            (ComposeReason::NoFile, "/srv/sbx-shop/compose.yml")
        );
        let started = present(shop.act(&target, ComposeAction::Start, None, |_| {}));
        assert_eq!(states(&started), "web=running");
        let down = shop.act(&target, ComposeAction::Down, None, |_| {});
        assert_eq!(down, Ok(ComposeOutcome::Gone));

        let file = ComposeTarget::File {
            path: "/srv/sbx-shop/compose.yml".to_string(),
        };
        let no_file = shop.read(&file).unwrap_err();
        assert_eq!(no_file.reason, ComposeReason::NoFile);
        shop.write(
            "compose.yml",
            "services:\n  web:\n    image: alpine:3\n    environment:\n      P: ${SBX_NOPE:?set it}\n",
        );
        let unset = shop.read(&file).unwrap_err();
        assert!(unset.detail.contains("set it"), "{}", unset.detail);
        shop.write(
            "Dockerfile",
            "FROM alpine:3\nRUN echo Permission denied; false\n",
        );
        shop.write(
            "compose.yml",
            &format!("services:\n{WEB}  made:\n    build: .\n"),
        );
        let failed = shop
            .act(&file, ComposeAction::Rebuild, None, |_| {})
            .unwrap_err();
        assert_eq!(failed.reason, ComposeReason::Failed);
        assert!(
            failed.detail.contains("failed to solve"),
            "{}",
            failed.detail
        );
        assert!(failed.project.is_none());
    }
}
