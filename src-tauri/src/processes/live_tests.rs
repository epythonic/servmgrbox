//! «Процессы» на настоящем sshd; серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::app_error::Refusal;
use crate::processes::{ProcessInfo, ProcessState};
use crate::remote_write::live_tests::{firewall_server_turn, sh};
use crate::server_call::ServerCall;
use crate::ssh::live_tests::{fw_server, systemd_server, Live};
use crate::sudo::live_tests::{root_client, LiveAccount, PASSWORD};
use crate::AppError;
use std::time::{Duration, Instant};

/// Процесс списка по номеру.
fn at(list: &ProcessList, pid: u32) -> Option<&ProcessInfo> {
    list.processes.iter().find(|one| one.pid == pid)
}

/// Запускает долгий процесс и возвращает его номер.
fn started(client: &mut SshClient, command: &str) -> u32 {
    sh(client, &format!("{command} >/dev/null 2>&1 & echo $!"))
        .parse()
        .unwrap()
}

/// Процесс с этим номером таким, каким его видит root.
fn target(live: &Live, id: &str, pid: u32) -> Target {
    let list = list(&ServerCall::new(&live.store, id), false).unwrap();
    Target {
        pid,
        started_ticks: at(&list, pid)
            .expect("the process is running")
            .started_ticks,
    }
}

/// Причина отказа.
fn reason(error: &AppError) -> ProcessReason {
    ProcessFailure::of(error)
        .unwrap_or_else(|| panic!("{error}"))
        .reason
}

/// Alpine без настоящего `ps`: нагрузка, память и время работы известны, а
/// процесс, который проснулся только что, виден сразу.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_load_is_the_current_one() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let busy = started(&mut root, "sh -c 'sleep 6; while :; do :; done'");
    std::thread::sleep(Duration::from_secs(8));
    let (live, id) = fw_server();
    let list = list(&ServerCall::new(&live.store, &id), true).unwrap();
    sh(&mut root, &format!("kill {busy}"));
    let process = at(&list, busy).unwrap();
    let ticks = process.cpu_ticks - process.earlier_cpu_ticks.unwrap();
    let seconds = list.uptime_seconds - list.earlier_uptime_seconds.unwrap();
    let percent = ticks as f64 * 100.0 / (seconds * f64::from(list.ticks_per_second));
    assert!(percent > 70.0, "{percent}");
    assert_eq!(process.user.as_deref(), Some("root"));
    assert!(process.memory_bytes.unwrap() > 0 && list.cores.unwrap() > 0);
    assert!(list.memory_total_bytes.unwrap() > 0 && !list.own_only);
}

/// Список совпадает с `/proc`, а помечены только процессы этого подключения.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_list_is_whole_and_knows_its_own_way() {
    let check = |live: &Live, id: &str| {
        let list = list(&ServerCall::new(&live.store, id), false).unwrap();
        let count = with_client(&ServerCall::new(&live.store, id), |client, _| {
            client.exec_ok("ls -d /proc/[0-9]* | wc -l")
        })
        .unwrap();
        let count: usize = count.trim().parse().unwrap();
        // Соседние тесты и сам подсчёт запускают свои процессы.
        assert!(list.processes.len().abs_diff(count) < 12, "{count}");
        let guards: Vec<&ProcessInfo> = list
            .processes
            .iter()
            .filter(|one| one.guards_access)
            .collect();
        assert!(
            guards.iter().any(|one| one.name.starts_with("sshd")),
            "{guards:?}"
        );
        assert!(guards.iter().all(|one| one.pid != 1));
        // Сеансов sshd на сервере больше, чем этот один.
        assert!(guards.len() <= 6, "{guards:?}");
        assert_eq!(at(&list, 1).unwrap().parent, 0);
    };
    {
        let _turn = firewall_server_turn();
        let (alpine, id) = fw_server();
        check(&alpine, &id);
    }
    let (debian, id, _turn) = systemd_server();
    check(&debian, &id);
}

/// Свой процесс завершается от пользователя, чужой — от root один раз.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_signal_is_sent_with_the_needed_rights() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let (watcher, id) = fw_server();
    for user in ["fwadmin", "fwpass"] {
        let mut live = LiveAccount::connect(user, PASSWORD);
        let own = started(&mut live.client, "sleep 300");
        let foreign = started(&mut root, "sleep 300");
        for pid in [own, foreign] {
            let target = target(&watcher, &id, pid);
            let answer = send(
                &mut live.client,
                &live.profile,
                &live.store,
                target,
                true,
                false,
            )
            .unwrap();
            assert_ne!(answer, SignalOutcome::Running, "{user}");
            let left = list(&ServerCall::new(&watcher.store, &id), false).unwrap();
            assert!(
                at(&left, pid).is_none_or(|one| one.state == ProcessState::Zombie),
                "{user}"
            );
        }
    }
    // Без пароля sudo чужой процесс остаётся, а причина названа.
    let foreign = started(&mut root, "sleep 300");
    let foreign = target(&watcher, &id, foreign);
    let mut live = LiveAccount::connect("fwpass", "not-the-password");
    let (profile, store) = (&live.profile, &live.store);
    let refused = send(&mut live.client, profile, store, foreign, true, false).unwrap_err();
    assert_eq!(reason(&refused), ProcessReason::PasswordRejected);
    assert_eq!(
        target(&watcher, &id, foreign.pid).started_ticks,
        foreign.started_ticks
    );
    sh(&mut root, &format!("kill {}", foreign.pid));
}

/// Сигнал не уходит тому, кто занял номер, PID 1, исчезнувшему процессу и sshd
/// этого подключения без согласия; пароль sudo для этого не нужен.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_signal_is_refused_when_it_must_not_be_sent() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let (live, id) = fw_server();
    let other = started(&mut root, "sleep 300");
    let refused = |target: Target, accepted: bool| {
        let error = signal(&ServerCall::new(&live.store, &id), target, true, accepted).unwrap_err();
        reason(&error)
    };
    let taken = Target {
        pid: other,
        started_ticks: 1,
    };
    assert_eq!(refused(taken, true), ProcessReason::Gone);
    let missing = Target {
        pid: 4_000_000,
        started_ticks: 1,
    };
    assert_eq!(refused(missing, true), ProcessReason::Gone);
    let init = target(&live, &id, 1);
    assert_eq!(refused(init, true), ProcessReason::Init);
    let list = list(&ServerCall::new(&live.store, &id), false).unwrap();
    let guard = list
        .processes
        .iter()
        .find(|one| one.guards_access && one.name.starts_with("sshd"))
        .unwrap();
    let guard = Target {
        pid: guard.pid,
        started_ticks: guard.started_ticks,
    };
    assert_eq!(refused(guard, false), ProcessReason::CutsAccess);
    assert_eq!(target(&live, &id, other).pid, other);
    sh(&mut root, &format!("kill {other}"));
}

/// Процесс, который не слушает TERM, назван работающим, и ответ приходит через
/// три секунды, а не через срок команды.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_deaf_process_is_told_to_be_running() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let (live, id) = fw_server();
    let deaf = started(
        &mut root,
        "sh -c 'trap \"\" TERM; while :; do sleep 1; done'",
    );
    std::thread::sleep(Duration::from_millis(300));
    let deaf = target(&live, &id, deaf);
    let since = Instant::now();
    let asked = signal(&ServerCall::new(&live.store, &id), deaf, false, false).unwrap();
    assert_eq!(asked, SignalOutcome::Running);
    assert!(since.elapsed() < Duration::from_secs(8));
    let forced = signal(&ServerCall::new(&live.store, &id), deaf, true, false).unwrap();
    assert_ne!(forced, SignalOutcome::Running);
}

/// Процесс службы называет её, а закончившийся — что его нет.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_service_process_names_its_unit() {
    let (live, id, _turn) = systemd_server();
    let list = list(&ServerCall::new(&live.store, &id), false).unwrap();
    let journal = list
        .processes
        .iter()
        .find(|one| one.name == "systemd-journald")
        .expect("the name is not cut");
    let details = read(
        &ServerCall::new(&live.store, &id),
        journal.pid,
        journal.started_ticks,
    )
    .unwrap();
    let unit = details.unit.unwrap();
    assert_eq!(
        (unit.name.as_str(), unit.user),
        ("systemd-journald.service", false)
    );
    assert!(details.command.unwrap().contains("systemd-journald"));
    let gone = read(&ServerCall::new(&live.store, &id), journal.pid, 1).unwrap_err();
    assert_eq!(reason(&gone), ProcessReason::Gone);
}

/// С согласия завершён sshd этого подключения, а он принадлежит root. Связь
/// рвётся посреди работы скрипта, и это не отказ: сигнал мог дойти. Следующее
/// чтение подключается заново.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_ending_the_own_connection_is_not_called_a_refusal() {
    let _turn = firewall_server_turn();
    let live = Live::new();
    let server = live.trusted_server_as(2224, "fwpass");
    let draft = crate::storage::tests::server(serde_json::json!({
        "id": server.id, "name": "own", "host": "127.0.0.1", "username": "fwpass", "port": 2224,
        "password": "servmgrbox123", "sudoPassword": "servmgrbox123",
    }));
    let id = crate::storage::tests::save(&live.store, &draft).id;
    let before = list(&ServerCall::new(&live.store, &id), false).unwrap();
    let guard = before
        .processes
        .iter()
        .find(|one| one.guards_access && one.user_id == 0)
        .expect("the session of sshd belongs to root");
    let target = Target {
        pid: guard.pid,
        started_ticks: guard.started_ticks,
    };
    let error = signal(&ServerCall::new(&live.store, &id), target, false, true).unwrap_err();
    assert_eq!(ProcessFailure::of(&error), None, "{error}");
    let after = list(&ServerCall::new(&live.store, &id), false).unwrap();
    assert!(after
        .processes
        .iter()
        .all(|one| (one.pid, one.started_ticks) != (target.pid, target.started_ticks)));
}
