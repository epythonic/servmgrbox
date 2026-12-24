//! Раздел «Журналы»: журналы системы, контейнеров, проектов Compose и файлов.
//!
//! Живую передачу новых строк ведёт `log_stream.rs`; команду для неё собирает этот
//! модуль.

use crate::compose_target;
use crate::container_runtime;
use crate::container_runtime::{docker_since_shell_argument, run_container_log_command};
use crate::models::*;
use crate::remote_write::is_directory;
use crate::ssh::{
    bounded_output, command_error, detect_capabilities, is_permission_error, quote_shell,
    validate_unit_name, with_client, MAX_LOG_OUTPUT_BYTES,
};
use crate::storage::Store;
use crate::sudo::execute_privileged_bounded;
use ssh2::ErrorCode;
use std::path::{Path, PathBuf};

/// Последние строки журнала системы, контейнера, проекта Compose или файла.
pub fn logs(
    store: &Store,
    server_id: &str,
    request: &LogsRequest,
    operation_id: Option<&str>,
) -> Result<String, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        let command = log_command(client, profile, store, request, false)?;
        if reads_container(request) {
            let runtime = container_runtime::detect(client)?;
            run_container_log_command(client, profile, store, &runtime, &command)
        } else if needs_root(client, request)? {
            execute_privileged_bounded(client, profile, store, &command, MAX_LOG_OUTPUT_BYTES)
                .map(bounded_output)
        } else {
            run_log_command(client, profile, store, &command)
        }
    })
}

/// Команда чтения журнала. С `follow` она не завершается и передаёт новые строки.
pub(crate) fn log_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &LogsRequest,
    follow: bool,
) -> Result<String, String> {
    let lines = if follow {
        request.lines.min(5000)
    } else {
        request.lines.clamp(1, 5000)
    };
    match resolved_log_source(request) {
        "container" | "docker" => {
            let container =
                required_log_value(request.container.as_deref(), "Choose a container first")?;
            let runtime = container_runtime::detect(client)?;
            let mut command =
                docker_logs_command(&runtime.program, container, lines, request.since.as_deref())?;
            if follow {
                command = command.replacen(" logs ", " logs --follow ", 1);
                if lines == 0 {
                    command = command.replacen("--tail 1", "--tail 0", 1);
                }
            }
            Ok(command)
        }
        "compose" => {
            let mut args = format!("logs --tail {lines}");
            if follow {
                args.push_str(" --follow");
            }
            if let Some(since) = docker_since_shell_argument(request.since.as_deref())? {
                args.push_str(&format!(" --since {since}"));
            }
            if let Some(service) = request
                .service
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                validate_simple_log_name(service, "Compose service")?;
                args.push_str(&format!(" {}", quote_shell(service)));
            }
            compose_log_command(client, profile, store, request, &args)
        }
        "file" => {
            let path = required_log_value(request.file_path.as_deref(), "Choose a log file first")?;
            validate_log_path(path)?;
            let tail_flag = if follow { "-F" } else { "" };
            let tail = format!("tail -n {lines} {tail_flag} -- {}", quote_shell(path));
            if let Some(container) = request
                .container
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                let runtime = container_runtime::detect(client)?;
                let shell = container_runtime::container_shell(
                    client, profile, store, &runtime, container,
                )?;
                let program = &runtime.program;
                Ok(format!(
                    "{program} exec {} {} -c {}",
                    quote_shell(container),
                    quote_shell(shell),
                    quote_shell(&tail)
                ))
            } else {
                Ok(tail)
            }
        }
        "system" => {
            let capabilities = detect_capabilities(client)?;
            if capabilities.journalctl {
                let mut command = format!("journalctl -n {lines} --no-pager -o short-iso");
                if follow {
                    command.push_str(" --follow");
                }
                if let Some(service) = request
                    .service
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    validate_unit_name(service)?;
                    command.push_str(&format!(" -u {}", quote_shell(service)));
                }
                if let Some(since) = request
                    .since
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    command.push_str(&format!(" --since {}", quote_shell(since)));
                }
                if let Some(query) = request
                    .query
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    command.push_str(&format!(
                        " --grep {}",
                        quote_shell(&journal_grep_pattern(query))
                    ));
                }
                match request.severity.as_deref() {
                    Some("error") => command.push_str(" -p err"),
                    Some("warn") => command.push_str(" -p warning"),
                    Some("all") | None => {}
                    Some(_) => return Err("Unsupported log severity".to_string()),
                }
                Ok(command)
            } else if capabilities.logread {
                if follow {
                    return Err("Live streaming is unavailable for this syslog buffer".to_string());
                }
                Ok(format!("logread -l {lines}"))
            } else {
                Err("No supported system log source is available on this server".to_string())
            }
        }
        _ => Err("Unsupported log source".to_string()),
    }
}

/// Команда Compose для проекта, который назван в запросе.
fn compose_log_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &LogsRequest,
    args: &str,
) -> Result<String, String> {
    let name = required_log_value(
        request.compose_project.as_deref(),
        "Choose a Compose project first",
    )?;
    compose_target::project_log_command(client, profile, store, name, args)
}

/// Команда, которая ничего не меняет и показывает, хватает ли пользователю прав
/// на этот журнал. Нужна живым логам: их команду нельзя повторить от root.
pub(crate) fn log_access_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &LogsRequest,
) -> Result<String, String> {
    match resolved_log_source(request) {
        "system" => Ok("journalctl -n 1 --no-pager >/dev/null".to_string()),
        "container" | "docker" => {
            let container =
                required_log_value(request.container.as_deref(), "Choose a container first")?;
            Ok(format!(
                "{} inspect {} >/dev/null",
                container_runtime::detect(client)?.program,
                quote_shell(container)
            ))
        }
        "compose" => {
            let command = compose_log_command(client, profile, store, request, "ps")?;
            Ok(format!("{command} >/dev/null"))
        }
        "file" => {
            let path = required_log_value(request.file_path.as_deref(), "Choose a log file first")?;
            validate_log_path(path)?;
            if let Some(container) = request
                .container
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                let runtime = container_runtime::detect(client)?;
                let shell = container_runtime::container_shell(
                    client, profile, store, &runtime, container,
                )?;
                let program = &runtime.program;
                Ok(format!(
                    "{program} exec {} {} -c {}",
                    quote_shell(container),
                    quote_shell(shell),
                    quote_shell(&format!(
                        "if [ ! -e {path} ] || [ -r {path} ]; then exit 0; else echo 'Permission denied' >&2; exit 1; fi",
                        path = quote_shell(path)
                    ))
                ))
            } else {
                let path = quote_shell(path);
                Ok(format!(
                    "if [ ! -e {path} ] || [ -r {path} ]; then exit 0; else echo 'Permission denied' >&2; exit 1; fi"
                ))
            }
        }
        _ => Err("Unsupported log source".to_string()),
    }
}

/// Идёт ли журнал сразу от root. Так читается журнал проекта Compose, если root
/// нужен самой среде: программу искали с его правами, и у пользователя
/// соединения её может не быть.
pub(crate) fn needs_root(
    client: &mut crate::ssh::SshClient,
    request: &LogsRequest,
) -> Result<bool, String> {
    Ok(resolved_log_source(request) == "compose" && container_runtime::detect(client)?.as_root)
}

/// Берётся ли журнал через Docker или Podman: сам журнал контейнера либо файл
/// внутри него.
fn reads_container(request: &LogsRequest) -> bool {
    match resolved_log_source(request) {
        "container" | "docker" => true,
        "file" => request
            .container
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty()),
        _ => false,
    }
}

/// Настоящий источник журнала: заполненное поле важнее названия источника.
fn resolved_log_source(request: &LogsRequest) -> &str {
    if request
        .file_path
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        "file"
    } else if request
        .compose_project
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        "compose"
    } else if request
        .container
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        "container"
    } else {
        request.source.as_str()
    }
}

/// Обязательное поле запроса без пробелов по краям.
fn required_log_value<'a>(value: Option<&'a str>, message: &str) -> Result<&'a str, String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| message.to_string())
}

/// Проверяет, что путь к журналу абсолютный и занимает одну строку.
fn validate_log_path(path: &str) -> Result<(), String> {
    if !path.starts_with('/') || path.contains(['\n', '\r', '\0']) {
        return Err("Enter an absolute log file path".to_string());
    }
    Ok(())
}

/// Проверяет имя из букв, цифр, `_`, `-` и `.`.
fn validate_simple_log_name(value: &str, label: &str) -> Result<(), String> {
    if value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.'))
    {
        Ok(())
    } else {
        Err(format!("Invalid {label}"))
    }
}

/// Экранирует текст поиска: `journalctl --grep` ждёт регулярное выражение.
fn journal_grep_pattern(value: &str) -> String {
    let mut pattern = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(
            character,
            '\\' | '.' | '^' | '$' | '|' | '(' | ')' | '[' | ']' | '{' | '}' | '*' | '+' | '?'
        ) {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern
}

/// Команда `logs` для контейнера.
fn docker_logs_command(
    runtime: &str,
    container: &str,
    lines: u32,
    since: Option<&str>,
) -> Result<String, String> {
    let mut command = format!("{runtime} logs --tail {}", lines.clamp(1, 5000));
    if let Some(since) = docker_since_shell_argument(since)? {
        command.push_str(&format!(" --since {since}"));
    }
    // Строки, которые программа в контейнере написала в stderr, отдаются тоже
    // через stderr: без перенаправления они пропали бы.
    command.push_str(&format!(" {} 2>&1", quote_shell(container)));
    Ok(command)
}

/// Команда, которая читает последние строки журнала контейнера.
pub(crate) fn container_log_command(runtime: &str, container: &str, lines: u32) -> String {
    format!(
        "{runtime} logs --tail {lines} {} 2>&1",
        quote_shell(container)
    )
}

/// Читает журнал сначала от пользователя соединения, при отказе — от root.
/// Повтор допустим, потому что команда только читает.
fn run_log_command(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    command: &str,
) -> Result<String, String> {
    let output = client.exec_bounded(command, MAX_LOG_OUTPUT_BYTES)?;
    if output.exit_code == 0 {
        Ok(bounded_output(output.stdout))
    } else if is_permission_error(&output) {
        execute_privileged_bounded(client, profile, store, command, MAX_LOG_OUTPUT_BYTES)
            .map(bounded_output)
    } else {
        Err(command_error(&output))
    }
}

/// Файлы в `/var/log`, не глубже четырёх каталогов и не больше пятисот.
/// Недоступные вложенные каталоги пропускаются.
pub fn log_files(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<String>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let sftp = client.sftp()?;
        let mut pending = std::collections::VecDeque::from([(PathBuf::from("/var/log"), 0_u8)]);
        let mut files = Vec::new();
        while let Some((path, depth)) = pending.pop_front() {
            client.check_cancelled()?;
            let Ok(mut directory) = sftp.opendir(&path) else {
                if depth == 0 {
                    return Err("The remote /var/log directory is unavailable".to_string());
                }
                continue;
            };
            loop {
                client.check_cancelled()?;
                let (filename, stat) = match directory.readdir() {
                    Ok(entry) => entry,
                    Err(error) if error.code() == ErrorCode::Session(-16) => break,
                    Err(_) => break,
                };
                if filename == Path::new(".") || filename == Path::new("..") {
                    continue;
                }
                let full_path = path.join(filename);
                if is_directory(stat.perm) {
                    if depth < 4 {
                        pending.push_back((full_path, depth + 1));
                    }
                } else {
                    files.push(full_path.to_string_lossy().to_string());
                    if files.len() >= 500 {
                        pending.clear();
                        break;
                    }
                }
            }
        }
        files.sort();
        Ok(files)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Запрос журнала с этими полями.
    fn request(fields: serde_json::Value) -> LogsRequest {
        let mut request = serde_json::json!({ "source": "system", "lines": 100 });
        request
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        serde_json::from_value(request).unwrap()
    }

    /// Источник определяется заполненным полем: файл важнее Compose, а Compose
    /// важнее контейнера.
    #[test]
    fn the_source_follows_the_filled_field() {
        for (fields, source, in_container) in [
            (serde_json::json!({}), "system", false),
            (serde_json::json!({ "container": " " }), "system", false),
            (serde_json::json!({ "container": "web" }), "container", true),
            (
                serde_json::json!({ "container": "web", "composeProject": "shop" }),
                "compose",
                false,
            ),
            (
                serde_json::json!({ "composeProject": "shop", "filePath": "/b.log" }),
                "file",
                false,
            ),
            (
                serde_json::json!({ "container": "web", "filePath": "/b.log" }),
                "file",
                true,
            ),
        ] {
            let request = request(fields.clone());
            assert_eq!(resolved_log_source(&request), source, "{fields}");
            assert_eq!(reads_container(&request), in_container, "{fields}");
        }
    }

    /// Команда журнала контейнера: число строк ограничено, значения
    /// экранированы, stderr программы не теряется.
    #[test]
    fn container_logs_are_requested_with_limits() {
        assert_eq!(
            docker_logs_command("docker", "web", 0, None).unwrap(),
            "docker logs --tail 1 'web' 2>&1"
        );
        assert_eq!(
            docker_logs_command("podman", "a b", 9000, Some("1 hour ago")).unwrap(),
            "podman logs --tail 5000 --since '1h' 'a b' 2>&1"
        );
        assert!(docker_logs_command("docker", "web", 5, Some("a\nb")).is_err());
    }

    /// Текст поиска в журнале — не регулярное выражение.
    #[test]
    fn the_search_text_is_not_a_pattern() {
        assert_eq!(journal_grep_pattern("a.b*[c] (d)"), r"a\.b\*\[c\] \(d\)");
    }

    /// Путь журнала абсолютный и в одну строку, имя службы Compose простое.
    #[test]
    fn paths_and_names_are_checked() {
        assert!(validate_log_path("/var/log/my app.log").is_ok());
        for path in ["", "var/log/a", "/a\nb", "/a\0b"] {
            assert!(validate_log_path(path).is_err(), "{path:?}");
        }
        assert!(validate_simple_log_name("web_1.a-b", "Compose service").is_ok());
        assert_eq!(
            validate_simple_log_name("a b", "Compose service"),
            Err("Invalid Compose service".to_string())
        );
    }
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::ssh::live_tests::{fw_server, systemd_server};
    use crate::sudo::live_tests::{root_client, LiveAccount, PASSWORD};

    /// Журнал из файла читается от пользователя соединения, а закрытый — от
    /// root; список журналов находит файл.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_log_file_is_read_with_the_needed_rights() {
        let _turn = firewall_server_turn();
        let mut root = root_client();
        sh(
            &mut root,
            "mkdir -p /var/log/live-test && seq 1 20 > /var/log/live-test/open.log && cp /var/log/live-test/open.log /var/log/live-test/closed.log && chmod 600 /var/log/live-test/closed.log",
        );
        let mut live = LiveAccount::connect("fwadmin", PASSWORD);
        for name in ["open", "closed"] {
            let request: LogsRequest = serde_json::from_value(serde_json::json!({
                "source": "file", "lines": 3, "filePath": format!("/var/log/live-test/{name}.log"),
            }))
            .unwrap();
            let command = log_command(
                &mut live.client,
                &live.profile,
                &live.store,
                &request,
                false,
            )
            .unwrap();
            let text =
                run_log_command(&mut live.client, &live.profile, &live.store, &command).unwrap();
            assert_eq!(text.trim(), "18\n19\n20", "{name}");
            let access =
                log_access_command(&mut live.client, &live.profile, &live.store, &request).unwrap();
            let readable = live.client.exec(&access).unwrap().exit_code == 0;
            assert_eq!(readable, name == "open");
        }
        let (live, id) = fw_server();
        let files = log_files(&live.store, &id, None).unwrap();
        assert!(files.contains(&"/var/log/live-test/open.log".to_string()));
        sh(&mut root, "rm -r /var/log/live-test");
    }

    /// Журнал systemd: отбор по службе, тексту, важности и времени.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_journal_is_filtered() {
        let (live, id, _turn) = systemd_server();
        let mark = uuid::Uuid::new_v4().simple().to_string();
        crate::tier3::run_command(
            &live.store,
            &id,
            &format!("echo 'plain {mark} a.b' | systemd-cat -p info; echo 'broken {mark} axb' | systemd-cat -p err; journalctl --sync"),
            None,
        )
        .unwrap();
        let read = |fields: serde_json::Value| {
            let mut request = serde_json::json!({ "source": "system", "lines": 200 });
            request
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            let request: LogsRequest = serde_json::from_value(request).unwrap();
            logs(&live.store, &id, &request, None)
        };
        let all = read(serde_json::json!({ "query": mark })).unwrap();
        assert!(all.contains("plain") && all.contains("broken"), "{all}");
        // Точка в запросе — это точка, а не любой символ.
        let exact = read(serde_json::json!({ "query": format!("{mark} a.b") })).unwrap();
        assert!(
            exact.contains("plain") && !exact.contains("broken"),
            "{exact}"
        );
        let errors = read(serde_json::json!({ "query": mark, "severity": "error" })).unwrap();
        assert!(
            !errors.contains("plain") && errors.contains("broken"),
            "{errors}"
        );
        let unit = read(serde_json::json!({ "service": "zz-failed.service" })).unwrap();
        assert!(
            unit.contains("zz-failed.service") && !unit.contains(&mark),
            "{unit}"
        );
        let recent = read(serde_json::json!({ "query": mark, "since": "1 hour ago" })).unwrap();
        assert!(recent.contains("plain"));
        assert!(read(serde_json::json!({ "severity": "loud" })).is_err());
    }
}
