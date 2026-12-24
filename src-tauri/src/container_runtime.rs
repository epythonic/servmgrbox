//! Среда контейнеров на сервере: какая программа доступна и с какими правами.
//!
//! Права выясняет проба, которая ничего не меняет, до первого действия.
//! Дальше все команды Docker и Podman идут с этими правами и не повторяются:
//! слова «permission denied» в выводе могли принадлежать программе внутри
//! контейнера, уже что-то изменившей (`docs/AUDIT.md`, пункт 1.9).

use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::models::ServerProfile;
use crate::ssh::{
    bounded_output, command_error, detect_capabilities, is_permission_error, is_permission_message,
    quote_shell, ContainerRuntime, ExecOutput, SshClient, COMMAND_TIMEOUT, MAX_LOG_OUTPUT_BYTES,
};
use crate::storage::Store;
use crate::sudo::{self, RootMethod};
use std::time::Duration;

const MAX_PROBE_OUTPUT_BYTES: usize = 64 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
/// Оболочки, которые ищутся в контейнере, по порядку.
const SHELLS: [&str; 4] = ["/bin/sh", "/bin/bash", "/bin/ash", "/bin/zsh"];

/// Ошибка для мест, где у отказа нет кода.
const NO_SHELL: &str =
    "No supported command shell was found in this container. It may use a distroless image.";

/// Ответ `docker ps` или `podman ps`.
#[derive(Debug, PartialEq, Eq)]
enum Probe {
    /// Пользователь соединения работает со средой сам.
    Usable,
    /// Среда есть, но доступ пользователю закрыт.
    NeedsRoot,
    /// Среда не отвечает; причина в тексте.
    Broken(String),
}

/// Разбирает ответ пробы. Её вывод принадлежит самой программе, поэтому отказ
/// в правах здесь можно узнавать по тексту.
fn classify(output: &ExecOutput) -> Probe {
    if output.exit_code == 0 {
        Probe::Usable
    } else if is_permission_error(output) {
        Probe::NeedsRoot
    } else {
        Probe::Broken(command_error(output))
    }
}

/// Находит среду контейнеров или возвращает текст ошибки, что её нет.
pub(crate) fn detect(client: &mut SshClient) -> Result<ContainerRuntime, String> {
    find(client)?.map_err(|reasons| {
        if reasons.is_empty() {
            "Docker or Podman is not installed on this server".to_string()
        } else {
            format!("No usable container runtime is available. {reasons}")
        }
    })
}

/// Находит среду контейнеров и права для неё. Ответ помнит соединение.
///
/// Среда, доступная пользователю напрямую, предпочитается той, что требует
/// root, даже если та стоит первой. Внутренняя ошибка — среды нет или она не
/// отвечает: в ней ответы программ, а пустая строка значит, что программ нет.
pub(crate) fn find(client: &mut SshClient) -> Result<Result<ContainerRuntime, String>, String> {
    if let Some(runtime) = client.container_runtime() {
        return Ok(Ok(runtime.clone()));
    }
    let capabilities = detect_capabilities(client)?;
    let mut needs_root = None;
    let mut diagnostics = Vec::new();
    for (program, available) in [
        ("docker", capabilities.docker),
        ("podman", capabilities.podman),
    ] {
        if !available {
            continue;
        }
        let probe = match client.exec_bounded_with_timeout(
            // Не `info`: Docker 20.10 пишет в нём об отказе в stdout.
            &format!("{program} ps -q >/dev/null"),
            MAX_PROBE_OUTPUT_BYTES,
            PROBE_TIMEOUT,
        ) {
            Ok(output) => classify(&output),
            Err(error) => Probe::Broken(error),
        };
        let runtime = |as_root| ContainerRuntime {
            program: program.to_string(),
            as_root,
        };
        match probe {
            Probe::Usable => {
                client.remember_container_runtime(Some(runtime(false)));
                return Ok(Ok(runtime(false)));
            }
            Probe::NeedsRoot => {
                needs_root.get_or_insert(runtime(true));
            }
            Probe::Broken(reason) => diagnostics.push(format!("{program}: {reason}")),
        }
    }
    if let Some(runtime) = needs_root {
        client.remember_container_runtime(Some(runtime.clone()));
        return Ok(Ok(runtime));
    }
    Ok(Err(diagnostics.join("; ")))
}

/// Выполняет команду среды один раз с найденными правами. Код выхода не
/// считается ошибкой.
///
/// После отказа в правах найденная среда забывается: следующее действие
/// проверит доступ заново. Само действие не повторяется.
pub(crate) fn run(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    command: &str,
    max_output_bytes: Option<usize>,
    idle: Duration,
) -> Result<ExecOutput, String> {
    let result = sudo::run_as(
        client,
        profile,
        store,
        runtime.as_root,
        command,
        max_output_bytes,
        idle,
    );
    let denied = match &result {
        Ok(output) => output.exit_code != 0 && is_permission_error(output),
        Err(_) => true,
    };
    if denied {
        client.remember_container_runtime(None);
    }
    result
}

/// Выполняет читающий POSIX-скрипт с правами среды и возвращает его stdout.
pub(crate) fn run_script(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    script: &str,
    arguments: &[&str],
    max_output_bytes: usize,
) -> Result<String, String> {
    let result = if runtime.as_root {
        sudo::execute_privileged_posix_script_bounded(
            client,
            profile,
            store,
            script,
            arguments,
            max_output_bytes,
        )
    } else {
        client.exec_posix_script_bounded(script, arguments, max_output_bytes)
    };
    if result
        .as_ref()
        .is_err_and(|error| is_permission_message(error))
    {
        client.remember_container_runtime(None);
    }
    result
}

/// Ищет оболочку в контейнере. `probe` запускает в нём `ОБОЛОЧКА -c exit`;
/// коды 126 и 127 значат, что такой оболочки нет. `None` — нет ни одной.
fn first_shell(
    mut probe: impl FnMut(&str) -> Result<ExecOutput, String>,
) -> Result<Option<&'static str>, String> {
    for shell in SHELLS {
        let output = probe(shell)?;
        match output.exit_code {
            0 => return Ok(Some(shell)),
            126 | 127 => {}
            _ => return Err(command_error(&output)),
        }
    }
    Ok(None)
}

/// Как `first_shell`, но отсутствие оболочки — ошибка с текстом.
pub(crate) fn find_shell(
    probe: impl FnMut(&str) -> Result<ExecOutput, String>,
) -> Result<&'static str, String> {
    first_shell(probe)?.ok_or_else(|| NO_SHELL.to_string())
}

/// Ищет оболочку в контейнере по имени или идентификатору; её отсутствие —
/// ошибка с текстом.
pub(crate) fn container_shell(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    container: &str,
) -> Result<&'static str, String> {
    shell_in(client, profile, store, runtime, container)?.ok_or_else(|| NO_SHELL.to_string())
}

/// Ищет оболочку в контейнере; `None` — нет ни одной.
fn shell_in(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    container: &str,
) -> Result<Option<&'static str>, String> {
    first_shell(|shell| {
        let command = format!(
            "{} exec {} {} -c exit",
            runtime.program,
            quote_shell(container),
            quote_shell(shell)
        );
        run(
            client,
            profile,
            store,
            runtime,
            &command,
            None,
            COMMAND_TIMEOUT,
        )
    })
}

/// Готовит команду терминала в запущенном контейнере; возвращает её и
/// найденную оболочку. Терминал не может ввести пароль sudo за пользователя,
/// поэтому нужен прямой доступ или sudo без пароля.
pub(crate) fn terminal_command(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    container: &str,
) -> Result<(String, &'static str), String> {
    let runtime = detect(client)?;
    let through_sudo = runtime.as_root
        && match sudo::root_method(client)? {
            RootMethod::AlreadyRoot => false,
            RootMethod::Passwordless => true,
            RootMethod::NeedsPassword => {
                return Err(
                    ContainerFailure::new(ContainerReason::SudoPassword, container).into_error(),
                )
            }
        };
    let inspect = format!(
        "{} inspect --format {} {}",
        runtime.program,
        quote_shell("{{.State.Running}}"),
        quote_shell(container)
    );
    let state = run(
        client,
        profile,
        store,
        &runtime,
        &inspect,
        Some(MAX_PROBE_OUTPUT_BYTES),
        COMMAND_TIMEOUT,
    )?;
    if state.exit_code != 0 {
        return Err(command_error(&state));
    }
    if state.stdout.trim() != "true" {
        return Err(ContainerFailure::new(ContainerReason::NotRunning, container).into_error());
    }
    let shell = shell_in(client, profile, store, &runtime, container)?
        .ok_or_else(|| ContainerFailure::new(ContainerReason::NoShell, container).into_error())?;
    let command = format!(
        "exec {} exec -it {} {}",
        runtime.program,
        quote_shell(container),
        quote_shell(shell)
    );
    Ok((
        if through_sudo {
            format!("exec sudo -n sh -c {}", quote_shell(&command))
        } else {
            command
        },
        shell,
    ))
}

/// Читает журнал или описание через Docker или Podman с правами, которые
/// нужны этой среде.
pub(crate) fn run_container_log_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    command: &str,
) -> Result<String, String> {
    let output = run(
        client,
        profile,
        store,
        runtime,
        command,
        Some(MAX_LOG_OUTPUT_BYTES),
        COMMAND_TIMEOUT,
    )?;
    if output.exit_code == 0 {
        Ok(bounded_output(output.stdout))
    } else {
        Err(command_error(&output))
    }
}

/// Команда Compose для проекта через ту программу, которая есть на сервере.
pub(crate) fn compose_command(path: &str, args: &str) -> String {
    let path = quote_shell(path);
    format!(
        "if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then docker compose -f {path} {args}; elif command -v docker-compose >/dev/null 2>&1; then docker-compose -f {path} {args}; elif command -v podman-compose >/dev/null 2>&1; then podman-compose -f {path} {args}; else echo 'Docker Compose is unavailable' >&2; exit 127; fi"
    )
}

/// Фильтр времени в записи, понятной Docker. `None`, если он не задан.
fn docker_since_argument(since: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = since.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value
        .chars()
        .any(|character| matches!(character, '\0' | '\n' | '\r'))
    {
        return Err("Invalid log time filter".to_string());
    }
    let value = match value {
        "1 hour ago" => "1h".to_string(),
        "today" => "today".to_string(),
        _ => value.to_string(),
    };
    Ok(Some(value))
}

/// Фильтр времени для `--since`, готовый для команды. Начало сегодняшнего дня
/// вычисляет сервер по своим часам.
pub(crate) fn docker_since_shell_argument(since: Option<&str>) -> Result<Option<String>, String> {
    let Some(value) = docker_since_argument(since)? else {
        return Ok(None);
    };
    if value == "today" {
        return Ok(Some(
            "\"$(date '+%Y-%m-%dT00:00:00%z' | sed 's/\\([+-][0-9][0-9]\\)\\([0-9][0-9]\\)$/\\1:\\2/')\""
                .to_string(),
        ));
    }
    Ok(Some(quote_shell(&value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Вывод команды с этим кодом и stderr.
    fn output(exit_code: i32, stderr: &str) -> ExecOutput {
        ExecOutput {
            stdout: String::new(),
            stderr: stderr.to_string(),
            exit_code,
        }
    }

    /// Закрытый сокет отличается от остановленной службы.
    #[test]
    fn a_closed_socket_is_told_from_a_stopped_daemon() {
        assert_eq!(
            classify(&output(0, "WARNING: permission denied")),
            Probe::Usable
        );
        let closed = "permission denied while trying to connect to the docker API";
        assert_eq!(classify(&output(1, closed)), Probe::NeedsRoot);
        let stopped = "failed to connect to the docker API at unix:///var/run/docker.sock";
        assert_eq!(
            classify(&output(1, stopped)),
            Probe::Broken(stopped.to_string())
        );
    }

    /// Отсутствующая оболочка пропускается, другая ошибка останавливает поиск.
    #[test]
    fn the_first_working_shell_is_used() {
        let mut tried = Vec::new();
        let found = find_shell(|shell| {
            tried.push(shell.to_string());
            Ok(output(
                if shell == "/bin/ash" { 0 } else { 126 },
                "permission denied",
            ))
        });
        assert_eq!(found, Ok("/bin/ash"));
        assert_eq!(tried, ["/bin/sh", "/bin/bash", "/bin/ash"]);
        assert!(find_shell(|_| Ok(output(127, "")))
            .unwrap_err()
            .contains("distroless"));
        assert_eq!(
            find_shell(|_| Ok(output(1, "no such container"))),
            Err("no such container".to_string())
        );
    }

    /// Фильтр времени: «сегодня» считает сервер, остальное экранируется.
    #[test]
    fn the_time_filter_is_quoted() {
        assert_eq!(docker_since_shell_argument(None), Ok(None));
        assert_eq!(docker_since_shell_argument(Some(" ")), Ok(None));
        assert_eq!(
            docker_since_shell_argument(Some("2h; id")),
            Ok(Some("'2h; id'".to_string()))
        );
        let today = docker_since_shell_argument(Some("today")).unwrap().unwrap();
        assert!(
            today.starts_with("\"$(date '+%Y-%m-%dT00:00:00%z'"),
            "{today}"
        );
    }
}

/// Подставной Docker на `sbx-alpine-fw` для живых тестов этого раздела и
/// Compose; серверы и запуск описаны в `remote_write::live_tests`.
#[cfg(test)]
pub(crate) mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::sudo::live_tests::{root_client, LiveAccount, PASSWORD};

    /// Записывает каждый вызов с именем пользователя. Режимы: `open` —
    /// доступен всем, `closed` — только root, `stopped` — служба не отвечает.
    /// Команды в контейнере пишут «Permission denied» и завершаются с кодом 1.
    /// Ответы `ps` и `stats` берутся из одноимённых файлов рядом с журналом.
    const PROGRAM: &str = r#"#!/bin/sh
dir=/tmp/fake-docker
echo "$(id -un) $*" >> $dir/log
daemon() {
  case $(cat $dir/mode) in
    stopped) echo 'failed to connect to the docker API' >&2; exit 1 ;;
    closed) [ "$(id -u)" = 0 ] || { echo 'permission denied while trying to connect to the docker API' >&2; exit 1; } ;;
  esac
}
denied() { echo 'sh: /data: Permission denied' >&2; exit 1; }
# Docker 20.10 пишет об отказе info в stdout: по нему доступ не проверить.
if [ "$1" = info ]; then daemon 2>&1; exit 0; fi
if [ "$1" != compose ]; then
  daemon
  case "$*" in *' -c exit') exit 0 ;; inspect*) echo true ;; run*|exec*) denied ;; 'ps -a'*|stats*) cat "$dir/$1" 2>/dev/null ;; esac
  exit 0
fi
[ "$2" != version ] || exit 0
file=$3
shift 3
cat "$file" >/dev/null || exit 1
[ "$1" != config ] || exit 0
daemon
case "$*" in *' -c exit') ;; ps*) echo id ;; *) denied ;; esac
"#;

    /// Установленный подставной Docker; удаляется вместе со значением.
    pub(crate) struct FakeDocker {
        pub root: SshClient,
    }

    impl FakeDocker {
        /// Ставит программу. Вызывающий держит очередь к серверу.
        pub(crate) fn install() -> Self {
            let mut root = root_client();
            sh(
                &mut root,
                &format!(
                    "rm -rf /tmp/fake-docker; mkdir -m 777 /tmp/fake-docker; : > /tmp/fake-docker/log; chmod 666 /tmp/fake-docker/log; printf %s {} > /usr/bin/docker; chmod 755 /usr/bin/docker",
                    quote_shell(PROGRAM)
                ),
            );
            Self { root }
        }

        /// Меняет доступность службы.
        pub(crate) fn mode(&mut self, mode: &str) {
            sh(
                &mut self.root,
                &format!("echo {mode} > /tmp/fake-docker/mode"),
            );
        }

        /// Вызовы, в которых есть `text`, с прошлого обращения.
        pub(crate) fn calls(&mut self, text: &str) -> Vec<String> {
            sh(
                &mut self.root,
                "cat /tmp/fake-docker/log; : > /tmp/fake-docker/log",
            )
            .lines()
            .filter(|line| line.contains(text))
            .map(str::to_string)
            .collect()
        }
    }

    impl Drop for FakeDocker {
        /// Убирает программу и её журнал с сервера.
        fn drop(&mut self) {
            let _ = self.root.exec("rm -rf /usr/bin/docker /tmp/fake-docker");
        }
    }

    /// Доступ запоминается, а после отказа в правах проверяется заново.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_lost_access_is_probed_again() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        docker.mode("open");
        let mut live = LiveAccount::connect("fwadmin", PASSWORD);
        assert!(!detect(&mut live.client).unwrap().as_root);
        docker.mode("closed");
        let runtime = detect(&mut live.client).unwrap();
        assert!(!runtime.as_root, "the answer is remembered");
        let output = run(
            &mut live.client,
            &live.profile,
            &live.store,
            &runtime,
            "docker stop web",
            None,
            COMMAND_TIMEOUT,
        )
        .unwrap();
        assert_eq!(output.exit_code, 1);
        assert_eq!(docker.calls(" stop "), ["fwadmin stop web"]);
        assert!(detect(&mut live.client).unwrap().as_root);
    }

    /// Терминал контейнера идёт через sudo без пароля, а с паролем
    /// отклоняется с объяснением.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_container_terminal_needs_no_password() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        docker.mode("closed");
        for user in ["fwadmin", "fwshell"] {
            let mut live = LiveAccount::connect(user, PASSWORD);
            let (command, shell) =
                terminal_command(&mut live.client, &live.profile, &live.store, "web").unwrap();
            assert_eq!(shell, "/bin/sh");
            docker.calls("");
            live.client.exec(&command).unwrap();
            assert_eq!(docker.calls(""), ["root exec -it web /bin/sh"], "{user}");
        }
        let mut live = LiveAccount::connect("fwpass", PASSWORD);
        let error =
            terminal_command(&mut live.client, &live.profile, &live.store, "web").unwrap_err();
        let failure = ContainerFailure::parse(&error).unwrap();
        assert_eq!(failure.reason, ContainerReason::SudoPassword);
    }
}
