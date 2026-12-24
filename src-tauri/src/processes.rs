//! Раздел «Процессы»: список и отправка сигнала.

use crate::models::*;
use crate::paging::{page, page_limit};
use crate::ssh::{command_error, posix_script_command, with_client};
use crate::storage::Store;
use crate::sudo::execute_privileged;

/// Скрипт отправки сигнала; его проверяют и сценарии в `scripts/access/`.
const SIGNAL_SCRIPT: &str = include_str!("scripts/signal_process.sh");
/// Код `SIGNAL_SCRIPT`: процесса уже нет.
const SIGNAL_NO_PROCESS: i32 = 43;
/// Код `SIGNAL_SCRIPT`: процесс чужой, сигнал не отправлен.
const SIGNAL_NEEDS_ROOT: i32 = 44;

/// Страница процессов по убыванию нагрузки. Если `ps` не умеет сортировать
/// (BusyBox), порядок — как в `ps aux`, а время работы неизвестно.
pub fn processes(
    store: &Store,
    server_id: &str,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<Page<ProcessInfo>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let limit = page_limit(limit);
        let start = offset.saturating_add(1);
        let end = offset.saturating_add(limit).saturating_add(1);
        let fallback_start = start.saturating_add(1);
        let fallback_end = end.saturating_add(1);
        let output = client.exec_ok(&format!(
            "if ps -eo pid=,user=,%cpu=,%mem=,rss=,etimes=,args= --sort=-%cpu >/dev/null 2>&1; then printf 'servmgrbox-eo\\n'; ps -eo pid=,user=,%cpu=,%mem=,rss=,etimes=,args= --sort=-%cpu | sed -n '{start},{end}p'; else printf 'servmgrbox-aux\\n'; ps aux | sed -n '1p;{fallback_start},{fallback_end}p'; fi",
        ))?;
        let mut lines = output.lines();
        let layout = lines.next().unwrap_or_default();
        let mut processes = Vec::new();
        if layout == "servmgrbox-aux" {
            let headers = lines
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>();
            let column = |names: &[&str]| {
                headers
                    .iter()
                    .position(|header| names.iter().any(|name| header.eq_ignore_ascii_case(name)))
            };
            let Some(pid_index) = column(&["PID"]) else {
                return Ok(page(processes, limit));
            };
            let Some(user_index) = column(&["USER"]) else {
                return Ok(page(processes, limit));
            };
            let cpu_index = column(&["%CPU", "CPU"]);
            let memory_index = column(&["%MEM", "MEM"]);
            let rss_index = column(&["RSS"]);
            let command_index =
                column(&["COMMAND", "CMD"]).unwrap_or(headers.len().saturating_sub(1));
            for line in lines {
                let fields = line.split_whitespace().collect::<Vec<_>>();
                let Some(pid) = fields.get(pid_index).and_then(|value| value.parse().ok()) else {
                    continue;
                };
                let Some(user) = fields.get(user_index) else {
                    continue;
                };
                processes.push(ProcessInfo {
                    pid,
                    user: (*user).to_string(),
                    cpu_percent: cpu_index
                        .and_then(|index| fields.get(index))
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0.0),
                    memory_percent: memory_index
                        .and_then(|index| fields.get(index))
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(0.0),
                    rss_bytes: rss_index
                        .and_then(|index| fields.get(index))
                        .and_then(|value| value.parse::<u64>().ok())
                        .unwrap_or(0)
                        * 1024,
                    runtime_seconds: 0,
                    command: fields.get(command_index..).unwrap_or_default().join(" "),
                });
            }
            return Ok(page(processes, limit));
        }
        for line in lines {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 7 {
                continue;
            }
            let Ok(pid) = fields[0].parse() else { continue };
            let command_index = 6;
            processes.push(ProcessInfo {
                pid,
                user: fields[1].to_string(),
                cpu_percent: fields[2].parse().unwrap_or(0.0),
                memory_percent: fields[3].parse().unwrap_or(0.0),
                rss_bytes: fields[4].parse::<u64>().unwrap_or(0) * 1024,
                runtime_seconds: fields[5].parse().unwrap_or(0),
                command: fields[command_index..].join(" "),
            });
        }
        Ok(page(processes, limit))
    })
}

/// Завершает процесс: сигналом TERM или, с `force`, KILL.
pub fn signal_process(
    store: &Store,
    server_id: &str,
    pid: u32,
    force: bool,
    operation_id: Option<&str>,
) -> Result<(), String> {
    if pid == 0 {
        return Err("Refusing to signal PID 0".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        send_signal(client, profile, store, pid, force)
    })
}

/// Отправляет сигнал процессу один раз: от пользователя соединения или, если
/// процесс чужой, от root.
fn send_signal(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    pid: u32,
    force: bool,
) -> Result<(), String> {
    let signal = if force { "KILL" } else { "TERM" };
    let output = client.exec_with_input(
        &posix_script_command("env LC_ALL=C sh -s", &[&pid.to_string(), signal]),
        Some(SIGNAL_SCRIPT.as_bytes()),
    )?;
    match output.exit_code {
        0 => Ok(()),
        SIGNAL_NO_PROCESS => Err(format!("There is no process {pid} on the server anymore")),
        SIGNAL_NEEDS_ROOT => {
            execute_privileged(client, profile, store, &format!("kill -{signal} {pid}")).map(|_| ())
        }
        _ => Err(command_error(&output)),
    }
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::ssh::live_tests::fw_server;
    use crate::sudo::live_tests::{root_client, LiveAccount, PASSWORD};

    /// Страницы процессов не пересекаются и сообщают о продолжении.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_processes_are_listed_by_pages() {
        let _turn = firewall_server_turn();
        let mut root = root_client();
        sh(
            &mut root,
            "for i in 1 2 3; do sleep 47 >/dev/null 2>&1 & done",
        );
        let (live, id) = fw_server();
        let all = processes(&live.store, &id, 0, 500, None).unwrap();
        assert!(!all.has_more);
        let sleeping = all.items.iter().filter(|item| item.command == "sleep 47");
        assert!(sleeping.clone().count() >= 3);
        assert!(sleeping
            .clone()
            .all(|item| item.user == "root" && item.pid > 1));
        let first = processes(&live.store, &id, 0, 2, None).unwrap();
        assert_eq!((first.items.len(), first.has_more), (2, true));
        assert_eq!(first.items[0].pid, 1);
        let second = processes(&live.store, &id, 2, 2, None).unwrap();
        assert!(second
            .items
            .iter()
            .all(|item| item.pid > first.items[1].pid));
    }

    /// Свой процесс завершается от пользователя, чужой — от root, а об
    /// отсутствующем говорится прямо, даже без пароля sudo.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_signal_is_sent_with_the_needed_rights() {
        let _turn = firewall_server_turn();
        let mut root = root_client();
        for user in ["fwadmin", "fwpass"] {
            let mut live = LiveAccount::connect(user, PASSWORD);
            let start = "sleep 300 >/dev/null 2>&1 & echo $!";
            let own = sh(&mut live.client, start).parse::<u32>().unwrap();
            let foreign = sh(&mut root, start).parse::<u32>().unwrap();
            for pid in [own, foreign] {
                send_signal(&mut live.client, &live.profile, &live.store, pid, true).unwrap();
                let state =
                    format!("grep -s '^State:' /proc/{pid}/status | grep -v Z || echo gone");
                assert_eq!(sh(&mut root, &state), "gone", "{user}");
            }
        }
        let mut live = LiveAccount::connect("fwpass", "not-the-password");
        let error = send_signal(
            &mut live.client,
            &live.profile,
            &live.store,
            4_000_000,
            false,
        )
        .unwrap_err();
        assert!(error.contains("no process"), "{error}");
    }
}
