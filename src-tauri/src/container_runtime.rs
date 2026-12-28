//! Среда контейнеров на сервере: какая программа доступна и с какими правами.
//!
//! Права выясняет проба, которая ничего не меняет, до первого действия.
//! Дальше все команды Docker и Podman идут с этими правами и не повторяются:
//! слова «permission denied» в выводе могли принадлежать программе внутри
//! контейнера, уже что-то изменившей (`docs/AUDIT.md`, пункт 1.9).

use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::models::ServerProfile;
use crate::ssh::{
    command_error, detect_capabilities, is_permission_error, is_permission_message, quote_shell,
    ContainerRuntime, ExecOutput, SshClient, COMMAND_TIMEOUT,
};
use crate::storage::Store;
use crate::sudo::{self, RootMethod};
use crate::AppError;
use std::time::Duration;

const MAX_PROBE_OUTPUT_BYTES: usize = 64 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
/// Оболочки, которые ищутся в контейнере, по порядку.
const SHELLS: [&str; 4] = ["/bin/sh", "/bin/bash", "/bin/ash", "/bin/zsh"];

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
pub(crate) fn detect(client: &mut SshClient) -> Result<ContainerRuntime, AppError> {
    find(client)?.map_err(|reasons| {
        if reasons.is_empty() {
            "Docker or Podman is not installed on this server".into()
        } else {
            format!("No usable container runtime is available. {reasons}").into()
        }
    })
}

/// Находит среду контейнеров и права для неё. Ответ помнит соединение.
///
/// Внутренняя ошибка — среды нет или она не отвечает: в ней ответы программ, а
/// пустая строка значит, что программ нет.
pub(crate) fn find(client: &mut SshClient) -> Result<Result<ContainerRuntime, String>, AppError> {
    if let Some(known) = client.container_runtime() {
        return Ok(Ok(known.clone()));
    }
    let capabilities = detect_capabilities(client)?;
    let installed = [
        ("docker", capabilities.docker),
        ("podman", capabilities.podman),
    ]
    .into_iter()
    .filter_map(|(program, present)| present.then_some(program));
    let found = choose(installed, |program| probe(client, program))?;
    if let Ok(runtime) = &found {
        client.remember_container_runtime(Some(runtime.clone()));
    }
    Ok(found)
}

/// Спрашивает программу, пустит ли она пользователя соединения. Ничего не меняет.
/// Программа, которая не ответила в срок, считается неисправной, а отмена и
/// вопросы приложения остаются ошибками.
fn probe(client: &mut SshClient, program: &str) -> Result<Probe, AppError> {
    // Не `info`: Docker 20.10 пишет в нём об отказе в stdout.
    let command = format!("{program} ps -q >/dev/null");
    match client.exec_bounded_with_timeout(&command, MAX_PROBE_OUTPUT_BYTES, PROBE_TIMEOUT) {
        Ok(output) => Ok(classify(&output)),
        Err(error) if error.is_decided() => Err(error),
        Err(error) => Ok(Probe::Broken(error.to_string())),
    }
}

/// Выбирает среду. Доступная пользователю напрямую предпочитается той, что
/// требует root, даже если та стоит первой: root без нужды не берут.
fn choose(
    programs: impl Iterator<Item = &'static str>,
    mut probe: impl FnMut(&str) -> Result<Probe, AppError>,
) -> Result<Result<ContainerRuntime, String>, AppError> {
    let runtime = |program: &str, as_root| ContainerRuntime {
        program: program.to_string(),
        as_root,
    };
    let mut closed = None;
    let mut complaints = Vec::new();
    for program in programs {
        match probe(program)? {
            Probe::Usable => return Ok(Ok(runtime(program, false))),
            Probe::NeedsRoot => closed = closed.or(Some(program)),
            Probe::Broken(reason) => complaints.push(format!("{program}: {reason}")),
        }
    }
    Ok(closed
        .map(|program| runtime(program, true))
        .ok_or_else(|| complaints.join("; ")))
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
) -> Result<ExecOutput, AppError> {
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
) -> Result<String, AppError> {
    if !runtime.as_root {
        return run_script_without_root(
            client,
            script,
            arguments,
            max_output_bytes,
            COMMAND_TIMEOUT,
        );
    }
    let result = sudo::execute_privileged_posix_script_bounded(
        client,
        profile,
        store,
        script,
        arguments,
        max_output_bytes,
    );
    forget_if_denied(client, &result);
    result
}

/// Выполняет читающий скрипт от пользователя соединения, даже если среда требует
/// root: так читает то, что идёт само, по расписанию. `patience` — сколько ждать
/// вывода от зависшей программы.
pub(crate) fn run_script_without_root(
    client: &mut SshClient,
    script: &str,
    arguments: &[&str],
    max_output_bytes: usize,
    patience: Duration,
) -> Result<String, AppError> {
    let result = client.exec_posix_script_bounded_with_timeout(
        script,
        arguments,
        max_output_bytes,
        patience,
    );
    forget_if_denied(client, &result);
    result
}

/// После отказа в правах забывает найденную среду: права могли измениться, и
/// следующее чтение проверит их заново.
fn forget_if_denied(client: &mut SshClient, result: &Result<String, AppError>) {
    let denied = |error: &AppError| is_permission_message(&error.to_string());
    if result.as_ref().is_err_and(denied) {
        client.remember_container_runtime(None);
    }
}

/// Ищет оболочку в контейнере. `probe` запускает в нём `ОБОЛОЧКА -c exit`;
/// коды 126 и 127 значат, что такой оболочки нет. `None` — нет ни одной.
fn first_shell(
    mut probe: impl FnMut(&str) -> Result<ExecOutput, AppError>,
) -> Result<Option<&'static str>, AppError> {
    for shell in SHELLS {
        let output = probe(shell)?;
        match output.exit_code {
            0 => return Ok(Some(shell)),
            126 | 127 => {}
            _ => return Err(command_error(&output).into()),
        }
    }
    Ok(None)
}

/// Ищет оболочку в контейнере; `None` — нет ни одной.
pub(crate) fn find_shell(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    container: &str,
) -> Result<Option<&'static str>, AppError> {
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

/// Проверяет, что контейнер работает: в остановленном терминал не открыть.
fn ensure_running(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    container: &str,
) -> Result<(), AppError> {
    let command = format!(
        "{} inspect --format '{{{{.State.Running}}}}' {}",
        runtime.program,
        quote_shell(container)
    );
    let limit = Some(MAX_PROBE_OUTPUT_BYTES);
    let state = run(
        client,
        profile,
        store,
        runtime,
        &command,
        limit,
        COMMAND_TIMEOUT,
    )?;
    match state.successful()?.trim() {
        "true" => Ok(()),
        _ => Err(ContainerFailure::new(ContainerReason::NotRunning, container).into()),
    }
}

/// Готовит команду терминала в запущенном контейнере; возвращает её и
/// найденную оболочку. Терминал не может ввести пароль sudo за пользователя,
/// поэтому нужен прямой доступ или sudo без пароля.
pub(crate) fn terminal_command(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    container: &str,
) -> Result<(String, &'static str), AppError> {
    let runtime = detect(client)?;
    let through_sudo = runtime.as_root
        && match sudo::root_method(client)? {
            RootMethod::AlreadyRoot => false,
            RootMethod::Passwordless => true,
            RootMethod::NeedsPassword => {
                return Err(ContainerFailure::new(ContainerReason::SudoPassword, container).into())
            }
        };
    ensure_running(client, profile, store, &runtime, container)?;
    let shell = find_shell(client, profile, store, &runtime, container)?.ok_or_else(|| {
        AppError::from(ContainerFailure::new(ContainerReason::NoShell, container))
    })?;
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

/// Сколько байтов журнала или описания отдаётся; о лишнем говорит последняя строка.
const MAX_LOG_OUTPUT_BYTES: usize = 1024 * 1024;

/// Читает журнал или описание через Docker или Podman с правами, которые
/// нужны этой среде.
pub(crate) fn run_container_log_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    command: &str,
) -> Result<String, AppError> {
    let output = run(
        client,
        profile,
        store,
        runtime,
        command,
        Some(MAX_LOG_OUTPUT_BYTES),
        COMMAND_TIMEOUT,
    )?;
    let truncated = output.truncated;
    let mut text = output.successful()?;
    if truncated {
        // Последний знак мог попасть на предел и прийти не целиком.
        text.truncate(text.trim_end_matches('\u{fffd}').len());
        text.push_str("\n\n[Output truncated at 1 MB by servmgrbox]");
    }
    Ok(text)
}

/// Команда, которая читает последние строки журнала контейнера.
pub(crate) fn container_log_command(runtime: &str, container: &str, lines: u32) -> String {
    format!(
        "{runtime} logs --tail {lines} {} 2>&1",
        quote_shell(container)
    )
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
            truncated: false,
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

    /// Доступная без root программа выбирается, даже если стоит второй; закрытая —
    /// когда другой нет; причины неисправных собираются вместе.
    #[test]
    fn a_program_open_to_the_user_is_preferred() {
        let pick = |docker: Probe, podman: Probe| {
            let mut answers = [docker, podman].into_iter();
            choose(["docker", "podman"].into_iter(), |_| {
                Ok(answers.next().unwrap())
            })
            .unwrap()
            .map(|runtime| (runtime.program, runtime.as_root))
        };
        let broken = |text: &str| Probe::Broken(text.to_string());
        assert_eq!(
            pick(Probe::NeedsRoot, Probe::Usable),
            Ok(("podman".to_string(), false))
        );
        assert_eq!(
            pick(Probe::NeedsRoot, Probe::NeedsRoot),
            Ok(("docker".to_string(), true))
        );
        assert_eq!(
            pick(broken("stopped"), Probe::NeedsRoot),
            Ok(("podman".to_string(), true))
        );
        assert_eq!(
            pick(broken("stopped"), broken("no space")),
            Err("docker: stopped; podman: no space".to_string())
        );
        assert_eq!(
            choose(std::iter::empty(), |_| Ok(Probe::Usable)),
            Ok(Err(String::new()))
        );
        // Отмена поиска не превращается в «среда не отвечает».
        assert_eq!(
            choose(["docker"].into_iter(), |_| Err(AppError::CANCELLED)),
            Err(AppError::CANCELLED)
        );
    }

    /// Отсутствующая оболочка пропускается, другая ошибка останавливает поиск.
    #[test]
    fn the_first_working_shell_is_used() {
        let mut tried = Vec::new();
        let found = first_shell(|shell| {
            tried.push(shell.to_string());
            Ok(output(
                if shell == "/bin/ash" { 0 } else { 126 },
                "permission denied",
            ))
        });
        assert_eq!(found, Ok(Some("/bin/ash")));
        assert_eq!(tried, ["/bin/sh", "/bin/bash", "/bin/ash"]);
        assert_eq!(first_shell(|_| Ok(output(127, ""))), Ok(None));
        assert_eq!(
            first_shell(|_| Ok(output(1, "no such container"))),
            Err(AppError::from("no such container"))
        );
    }
}

/// Подставной Docker на `sbx-alpine-fw` для живых тестов этого раздела и
/// Compose; серверы и запуск описаны в `remote_write::live_tests`.
#[cfg(test)]
pub(crate) mod live_tests {
    use super::*;
    use crate::app_error::Refusal;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::sudo::live_tests::{root_client, LiveAccount, PASSWORD};

    /// Записывает каждый вызов с именем пользователя. Режимы: `open` —
    /// доступен всем, `closed` — только root, `stopped` — служба не отвечает,
    /// `hidden` — как `closed`, и Compose есть только у root, `stuck` — доступен, но
    /// список контейнеров не отдаёт.
    /// Команды в контейнере пишут «Permission denied» и завершаются с кодом 1.
    /// Ответы `ps` и `stats` берутся из одноимённых файлов рядом с журналом.
    const PROGRAM: &str = r#"#!/bin/sh
dir=/tmp/fake-docker
echo "$(id -un) $*" >> $dir/log
daemon() {
  case $(cat $dir/mode) in
    stopped) echo 'failed to connect to the docker API' >&2; exit 1 ;;
    closed|hidden) [ "$(id -u)" = 0 ] || { echo 'permission denied while trying to connect to the docker API' >&2; exit 1; } ;;
  esac
}
denied() { echo 'sh: /data: Permission denied' >&2; exit 1; }
# Docker 20.10 пишет об отказе info в stdout: по нему доступ не проверить.
if [ "$1" = info ]; then daemon 2>&1; exit 0; fi
if [ "$1" != compose ]; then
  daemon
  case "$(cat $dir/mode) $*" in 'stuck ps -a'*) exec sleep 30 ;; esac
  case "$*" in *' -c exit') exit 0 ;; inspect*) echo true ;; run*|exec*) denied ;; 'ps -a'*|stats*) cat "$dir/$1" 2>/dev/null ;; esac
  exit 0
fi
if [ "$(cat $dir/mode)" = hidden ] && [ "$(id -u)" != 0 ]; then echo "docker: 'compose' is not a docker command" >&2; exit 1; fi
[ "$2" != version ] || exit 0
shift
file=compose.yml
while :; do case $1 in
  -f) file=$2; shift 2 ;;
  -p|--project-directory|--env-file) shift 2 ;;
  *) break ;;
esac; done
cat "$file" >/dev/null || exit 1
[ "$1" != config ] || exit 0
daemon
denied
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
        let failure = ContainerFailure::of(&error).unwrap();
        assert_eq!(failure.reason, ContainerReason::SudoPassword);
    }
}
