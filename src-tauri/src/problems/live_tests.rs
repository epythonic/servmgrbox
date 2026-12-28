//! Центр проблем на настоящих серверах. Серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::container_runtime::live_tests::FakeDocker;
use crate::package_upgrades::SecurityAnswer;
use crate::reboot_need::RebootNeed;
use crate::remote_write::live_tests::firewall_server_turn;
use crate::server_call::ServerCall;
use crate::ssh::live_tests::{docker_server, fw_server, systemd_server, Live};
use crate::ssh::with_client;
use crate::sudo::live_tests::{LiveAccount, PASSWORD};
use std::time::Instant;

/// Выполняет команду от root и возвращает её вывод.
fn sh(live: &Live, id: &str, command: &str) -> String {
    with_client(&ServerCall::new(&live.store, id), |client, _| {
        client.exec_ok(command)
    })
    .unwrap()
}

/// Частые признаки сервера и время чтения.
fn system_of(live: &Live, id: &str) -> SystemSignals {
    let began = Instant::now();
    let read = read(
        &ServerCall::new(&live.store, id),
        ProblemPart::System,
        false,
    )
    .unwrap();
    eprintln!("system signals took {:?}", began.elapsed());
    let ProblemSignals::System(signals) = read else {
        panic!("another part: {read:?}");
    };
    signals
}

/// Признаки контейнеров сервера.
fn containers_of(live: &Live, id: &str) -> ContainerSignals {
    let read = read(
        &ServerCall::new(&live.store, id),
        ProblemPart::Containers,
        false,
    )
    .unwrap();
    let ProblemSignals::Containers(signals) = read else {
        panic!("another part: {read:?}");
    };
    signals
}

/// Debian называет упавшую службу, память, нагрузку и диск с inode; там же видно,
/// что с исправлениями и перезагрузкой.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_failed_service_is_named() {
    let (live, id, _turn) = systemd_server();
    let signals = system_of(&live, &id);
    let FailedServices::Known { names } = &signals.services else {
        panic!("{:?}", signals.services);
    };
    assert!(
        names.contains(&"zz-failed.service".to_string()),
        "{names:?}"
    );
    assert!(signals.memory.is_some() && signals.load.is_some() && signals.cores.is_some());
    assert!(signals.uptime_seconds.is_some_and(|seconds| seconds > 0));
    let root = signals.disks.iter().find(|disk| disk.mount == "/").unwrap();
    assert!(root.space.is_some(), "{root:?}");

    let began = Instant::now();
    let read = read(
        &ServerCall::new(&live.store, &id),
        ProblemPart::Updates,
        false,
    )
    .unwrap();
    eprintln!("update signals took {:?}", began.elapsed());
    let ProblemSignals::Updates(updates) = read else {
        panic!("another part: {read:?}");
    };
    assert_eq!(updates.manager_name, "apt");
    assert_ne!(updates.updates.unwrap().answer, SecurityAnswer::Untold);
    assert!(!matches!(updates.reboot, RebootNeed::Needed { .. }));
}

/// На Alpine нет ни systemd, ни контейнеров, а менеджер об уязвимостях молчит.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_what_a_server_does_not_have_is_absent() {
    let _turn = firewall_server_turn();
    let (live, id) = fw_server();
    let signals = system_of(&live, &id);
    assert_eq!(signals.services, FailedServices::Absent);
    assert!(signals.memory.is_some() && signals.load.is_some() && signals.cores.is_some());
    assert!(signals.uptime_seconds.is_some_and(|seconds| seconds > 0));
    assert_eq!(containers_of(&live, &id), ContainerSignals::Absent);
}

/// Без доступа к Docker ответ — «нужен root», хотя sudo без пароля есть: в журнале
/// sudo ничего не появляется. Зависшая программа обрывается по сроку, а
/// соединение после этого работает.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_containers_are_never_read_as_root() {
    let _turn = firewall_server_turn();
    let mut docker = FakeDocker::install();
    docker.mode("closed");
    let mut live = LiveAccount::connect("fwadmin", PASSWORD);
    docker.root.exec_ok(": > /var/log/sudo.log").unwrap();
    assert_eq!(
        containers(&mut live.client).unwrap(),
        ContainerSignals::NeedsRoot
    );
    assert_eq!(
        docker.root.exec_ok("cat /var/log/sudo.log").unwrap(),
        "",
        "sudo was used"
    );
    assert_eq!(docker.calls(""), ["fwadmin ps -q"]);

    docker.mode("stuck");
    let mut live = LiveAccount::connect("fwadmin", PASSWORD);
    let began = Instant::now();
    let answer = containers(&mut live.client).unwrap();
    assert!(
        matches!(&answer, ContainerSignals::Failed { detail } if detail.contains("timed out")),
        "{answer:?}"
    );
    assert!(began.elapsed() < PATIENCE + Duration::from_secs(5));
    assert!(system(&mut live.client).unwrap().memory.is_some());
}

/// Docker: нездоровый и перезапускающийся названы, работающий и завершённый нет.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_troubled_containers_are_named_without_root() {
    let Some((live, id, _turn)) = docker_server() else {
        return;
    };
    let image = sh(
        &live,
        &id,
        "docker image ls --format '{{.Repository}}:{{.Tag}}' | head -n 1",
    );
    let image = image.trim();
    sh(&live, &id, &format!("docker run -d --name zz-fine {image} sleep 600 && docker run -d --name zz-sick --health-cmd false --health-interval 1s --health-retries 1 {image} sleep 600 && docker run -d --name zz-loop --restart always {image} false && docker run -d --name zz-done {image} true"));
    std::thread::sleep(Duration::from_secs(8));
    let found = containers_of(&live, &id);
    let ContainerSignals::Known { troubled, complete } = found else {
        panic!("{found:?}");
    };
    let mut named: Vec<_> = troubled
        .iter()
        .map(|container| (container.name.as_str(), container.trouble))
        .collect();
    named.sort_by_key(|(name, _)| *name);
    assert_eq!(
        named,
        [
            ("zz-loop", ContainerTrouble::Restarting),
            ("zz-sick", ContainerTrouble::Unhealthy)
        ]
    );
    assert!(complete);
    sh(&live, &id, "docker rm -f zz-fine zz-sick zz-loop zz-done");
}
