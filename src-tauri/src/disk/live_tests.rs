//! «Место на диске» на настоящем sshd; серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::app_error::Refusal;
use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::disk::DiskEntry;
use crate::remote_write::live_tests::{firewall_server_turn, sh};
use crate::server_call::ServerCall;
use crate::ssh::cancel_operation;
use crate::ssh::live_tests::{docker_server, fw_server, systemd_server, Live};
use crate::sudo::live_tests::root_client;

/// Измерение папки, которая есть на сервере.
fn measured(live: &Live, id: &str, folder: &str) -> DiskMeasurement {
    match measure(&ServerCall::new(&live.store, id), folder, 0).unwrap() {
        MeasureOutcome::Measured { measurement } => *measurement,
        MeasureOutcome::NoFolder => panic!("no folder {folder}"),
    }
}

/// Запись измерения по пути.
fn at<'a>(found: &'a DiskMeasurement, path: &str) -> Option<&'a DiskEntry> {
    found.entries.iter().find(|one| one.path == path)
}

/// Профиль пользователя `fwpass` с этим паролем sudo; без пароля — `None`.
fn with_password(live: &Live, password: Option<&str>) -> String {
    let server = live.trusted_server_as(2224, "fwpass");
    let draft = crate::storage::tests::server(serde_json::json!({
        "id": server.id, "name": "disk", "host": "127.0.0.1", "username": "fwpass", "port": 2224,
        "password": "servmgrbox123", "sudoPassword": password.unwrap_or_default(),
    }));
    crate::storage::tests::save(&live.store, &draft).id
}

/// Папка на Alpine с закрытой частью: 3 МБ видны всем, 5 МБ — только root.
fn folder_with_a_closed_part(root: &mut SshClient) -> String {
    let folder = format!("/srv/sbx-{}", uuid::Uuid::new_v4().simple());
    sh(
        root,
        &format!(
            "mkdir -p '{folder}/open  one' {folder}/closed && dd if=/dev/zero of='{folder}/open  one/file' bs=1M count=3 2>/dev/null && dd if=/dev/zero of={folder}/closed/file bs=1M count=5 2>/dev/null && chmod 700 {folder}/closed"
        ),
    );
    folder
}

/// Диски Alpine и Debian: системный есть и назван один раз, числа сходятся.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_every_disk_is_told_once() {
    let check = |live: &Live, id: &str| {
        let found = list(&ServerCall::new(&live.store, id)).unwrap();
        let roots: Vec<_> = found.iter().filter(|one| one.mount == "/").collect();
        assert_eq!(roots.len(), 1, "{found:?}");
        let space = roots[0].space.as_ref().unwrap();
        assert!(space.total_bytes >= space.used_bytes + space.available_bytes);
        assert!(roots[0].inodes.as_ref().unwrap().used > 0);
        assert!(found.iter().all(|one| !one.silent));
    };
    {
        let _turn = firewall_server_turn();
        let (alpine, id) = fw_server();
        check(&alpine, &id);
    }
    let (debian, id, _turn) = systemd_server();
    check(&debian, &id);
}

/// На сервере с работающим контейнером его слой диском не назван ни здесь, ни в
/// обзоре, а место контейнеров называет сама программа.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_layers_of_containers_are_not_disks() {
    let Some((live, id, _turn)) = docker_server() else {
        return;
    };
    with_client(&ServerCall::new(&live.store, &id), |client, _| {
        client.exec_ok("docker run -d --name disk-test alpine:3 sleep 300")
    })
    .unwrap();
    let found = list(&ServerCall::new(&live.store, &id)).unwrap();
    let overview = crate::overview::overview(&ServerCall::new(&live.store, &id)).unwrap();
    for disks in [&found, &overview.disks] {
        assert_eq!(disks.iter().filter(|one| one.mount == "/").count(), 1);
        assert!(
            disks
                .iter()
                .all(|one| one.file_system != "overlay" || one.mount == "/"),
            "{disks:?}"
        );
        assert!(disks.iter().any(|one| one.mount == "/var/lib/docker"));
    }
    let usage = container_usage(&ServerCall::new(&live.store, &id)).unwrap();
    assert_eq!(usage.program, "docker");
    let containers = usage
        .kinds
        .iter()
        .find(|one| one.name == "Containers")
        .unwrap();
    assert_eq!(containers.active, Some(1));
    assert!(usage.kinds.iter().any(|one| one.name == "Images"));
    with_client(&ServerCall::new(&live.store, &id), |client, _| {
        client.exec_ok("docker rm -f disk-test")
    })
    .unwrap();
}

/// Сервер без Docker и Podman отвечает отказом с причиной.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_server_without_containers_says_so() {
    let _turn = firewall_server_turn();
    let (live, id) = fw_server();
    let error = container_usage(&ServerCall::new(&live.store, &id)).unwrap_err();
    assert_eq!(
        ContainerFailure::of(&error).unwrap().reason,
        ContainerReason::Unavailable
    );
}

/// Пользователь с sudo измеряет и закрытые папки, без пароля или с неверным —
/// только открытые, и причина названа. Неверный пароль тратит одну попытку.
/// Оболочка входа csh ничего не меняет.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_folder_is_measured_with_the_best_rights() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let folder = folder_with_a_closed_part(&mut root);
    let closed = format!("{folder}/closed/file");
    let live = Live::new();
    let full = [
        with_password(&live, Some("servmgrbox123")),
        live.trusted_server_as(2224, "fwadmin").id,
    ];
    for id in full {
        let found = measured(&live, &id, &folder);
        assert_eq!(
            (found.gap.clone(), found.unread, found.cut),
            (None, 0, false)
        );
        assert!(at(&found, &closed).unwrap().bytes >= 5 << 20);
        assert!(at(&found, &format!("{folder}/open  one/file")).is_some());
        assert_eq!(found.entries[0].path, folder);
        assert!(found.used_bytes.unwrap() > 0 && !found.whole);
    }
    sh(&mut root, ": > /var/log/sudo.log");
    for (password, reason) in [
        (Some("not-the-password"), RightsGap::PasswordRejected),
        (None, RightsGap::PasswordMissing),
    ] {
        let id = with_password(&live, password);
        let found = measured(&live, &id, &folder);
        assert_eq!(found.gap.as_ref().unwrap().reason, reason);
        assert_eq!(found.unread, 1);
        assert!(at(&found, &closed).is_none());
        assert!(at(&found, &format!("{folder}/open  one")).is_some());
    }
    let log = sh(&mut root, "tr -d '\\n' < /var/log/sudo.log");
    assert_eq!(log.matches("incorrect password").count(), 1, "{log}");
    let csh = live.trusted_server_as(2224, "cshuser").id;
    assert!(at(&measured(&live, &csh, &folder), &folder).is_some());
    let missing = measure(&ServerCall::new(&live.store, &csh), "/no/such", 0).unwrap();
    assert!(matches!(missing, MeasureOutcome::NoFolder));
    sh(&mut root, &format!("rm -r {folder}"));
}

/// Весь диск Debian: корень больше всего остального, и найденное можно сверить
/// с занятым; удалённый открытый файл назван вместе с процессом.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_whole_disk_and_its_deleted_files() {
    let (live, id, _turn) = systemd_server();
    with_client(&ServerCall::new(&live.store, &id), |client, _| {
        client.exec_ok("sh -c 'exec 7>/var/sbx-gone.log; dd if=/dev/zero bs=1M count=3 >&7; rm /var/sbx-gone.log; exec sleep 20' >/dev/null 2>&1 & sleep 1")
    })
    .unwrap();
    let found = measured(&live, &id, "/");
    assert!(found.whole && !found.cut && found.used_bytes.unwrap() > 0);
    assert_eq!(found.entries[0].path, "/");
    assert!(at(&found, "/usr").is_some() && found.walked > 1000);
    let gone = found
        .held
        .iter()
        .find(|one| one.path == "/var/sbx-gone.log")
        .unwrap();
    assert_eq!((gone.bytes, gone.holders), (3 << 20, 1));
    assert_eq!(gone.mounts[0], "/");
    assert_eq!(gone.processes[0].name.as_deref(), Some("sleep"));
}

/// Возвращает на место программу du, подменённую на время теста.
struct SlowWalk(SshClient);

impl SlowWalk {
    /// Подменяет du обходом, который не кончается сам.
    fn start() -> Self {
        let mut root = root_client();
        sh(
            &mut root,
            "printf '#!/bin/sh\\ncase $1 in --*) exit 1;; esac\\nexec sleep 77\\n' > /usr/bin/du.slow && chmod +x /usr/bin/du.slow && mv /usr/bin/du.slow /usr/bin/du",
        );
        Self(root)
    }

    /// Сколько таких обходов сейчас идёт.
    fn running(&mut self) -> usize {
        sh(
            &mut self.0,
            "cat /proc/[0-9]*/cmdline 2>/dev/null | tr '\\0' ' ' | grep -o 'sleep 7[7]' | wc -l",
        )
        .parse()
        .unwrap()
    }
}

impl Drop for SlowWalk {
    /// Возвращает настоящую программу и тогда, когда тест упал.
    fn drop(&mut self) {
        let _ = self
            .0
            .exec_ok("ln -sf /bin/busybox /usr/bin/du; pkill -f 'sleep 7[7]'; true");
    }
}

/// Отмена останавливает обход на сервере и у root, и через sudo с паролем и без
/// него. Пока он идёт, экраны читают.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_cancelled_walk_is_stopped_on_the_server() {
    let _turn = firewall_server_turn();
    let mut slow = SlowWalk::start();
    let live = Live::new();
    for user in ["root", "fwpass", "fwadmin"] {
        let id = live.trusted_server_as(2224, user).id;
        let operation = format!("live-measure-{user}");
        std::thread::scope(|scope| {
            let (store, id, operation) = (&live.store, &id, operation.as_str());
            let walk = scope
                .spawn(move || measure(&ServerCall::new(store, id).within(operation), "/srv", 0));
            let since = Instant::now();
            while slow.running() == 0 {
                assert!(since.elapsed() < Duration::from_secs(20), "{user}");
                std::thread::sleep(Duration::from_millis(200));
            }
            let since = Instant::now();
            assert!(!list(&ServerCall::new(store, id)).unwrap().is_empty());
            assert!(since.elapsed() < Duration::from_secs(15), "{user}");
            assert!(!walk.is_finished(), "{user}");
            cancel_operation(operation);
            let error = walk.join().unwrap().unwrap_err();
            assert!(error.is_cancelled(), "{user}");
        });
        assert_eq!(slow.running(), 0, "{user}");
    }
}

/// Потеря связи тоже останавливает обход.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_lost_connection_stops_the_walk() {
    let _turn = firewall_server_turn();
    let mut slow = SlowWalk::start();
    let work = format!("/srv\n{}\n1024\n600", spelled("/srv"));
    let (command, input) = over_stdin(MEASURE_SCRIPT, &work, &new_mark());
    let mut client = root_client();
    let channel = client.open_channel().unwrap();
    let since = Instant::now();
    client
        .exec_live(channel, &command, &input, |_, _| {
            if since.elapsed() > Duration::from_secs(3) {
                LiveStep::Finish
            } else {
                LiveStep::Wait
            }
        })
        .unwrap();
    drop(client);
    let since = Instant::now();
    while slow.running() > 0 {
        assert!(since.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(200));
    }
}
