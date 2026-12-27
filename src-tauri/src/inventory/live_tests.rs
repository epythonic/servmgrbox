//! Опись на настоящих серверах. Серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::container_runtime::live_tests::FakeDocker;
use crate::remote_write::live_tests::firewall_server_turn;
use crate::ssh::live_tests::{docker_server, fw_server, systemd_server, Live};
use std::time::Instant;

/// Все части описи.
const PARTS: [InventoryPart; 5] = [
    InventoryPart::System,
    InventoryPart::Containers,
    InventoryPart::Services,
    InventoryPart::Ports,
    InventoryPart::Sites,
];

/// Выполняет команду от пользователя соединения и возвращает её вывод.
fn sh(live: &Live, id: &str, command: &str) -> String {
    with_client(&live.store, id, None, |client, _| client.exec_ok(command)).unwrap()
}

/// Читает часть описи и возвращает запись.
fn part(live: &Live, id: &str, part: InventoryPart, as_root: bool) -> InventoryRecord {
    let began = Instant::now();
    let record = read_part(&live.store, id, part, as_root, None)
        .unwrap()
        .unwrap();
    eprintln!("{part:?} took {:?}", began.elapsed());
    record
}

/// Debian с systemd: названы система, работающие и упавшие службы и порт SSH, а
/// контейнеров и веб-сервера нет — и это прочитано, а не неизвестно.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_debian_server_is_described() {
    let (live, id, _turn) = systemd_server();
    let records = PARTS.map(|wanted| part(&live, &id, wanted, false));
    for record in &records {
        assert!(
            record.read_at.is_some() && record.failure.is_none(),
            "{record:?}"
        );
        assert!(record.complete, "{record:?}");
    }
    let [system, containers, services, ports, sites] =
        records.map(|record| record.content.unwrap());
    assert!(
        matches!(&system, InventoryContent::System { distro: Some(name), architecture: Some(_) } if name.contains("Debian")),
        "{system:?}"
    );
    assert_eq!(containers, InventoryContent::Containers { items: None });
    let InventoryContent::Services {
        items: Some(services),
    } = services
    else {
        panic!("{services:?}");
    };
    let state = |name: &str| {
        let found = services.iter().find(|service| service.name == name);
        found.map(|service| service.active)
    };
    assert_eq!(state("ssh.service"), Some(ActiveState::Active));
    assert_eq!(state("zz-failed.service"), Some(ActiveState::Failed));
    let InventoryContent::Ports { items } = ports else {
        panic!("{ports:?}");
    };
    assert!(items.iter().any(|port| port.port == 22
        && port
            .program
            .as_deref()
            .is_some_and(|name| name.starts_with("sshd"))));
    assert!(matches!(sites, InventoryContent::Sites { servers, .. } if servers.is_empty()));
    assert_eq!(records::list(&live.store).unwrap().len(), PARTS.len());
}

/// Пользователь без прав: сама опись sudo не запускает, закрытое названо
/// нуждающимся в root, а по просьбе читается от root и дальше не теряется.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_root_is_used_only_when_asked() {
    let _turn = firewall_server_turn();
    let mut docker = FakeDocker::install();
    docker.mode("closed");
    docker
        .root
        .exec_ok("mkdir -p /etc/nginx/sites; printf '#!/bin/sh\\n' > /usr/sbin/nginx; chmod 755 /usr/sbin/nginx; echo 'http { include sites/*; }' > /etc/nginx/nginx.conf; echo 'server { server_name open.example; }' > /etc/nginx/sites/a; echo 'server { server_name closed.example; }' > /etc/nginx/sites/b; chmod 600 /etc/nginx/sites/b; : > /var/log/sudo.log")
        .unwrap();
    let (live, _) = fw_server();
    let user = live.trusted_server_as(2224, "fwpass").id;
    let found = PARTS.map(|wanted| part(&live, &user, wanted, false));
    let log = docker.root.exec_ok("cat /var/log/sudo.log").unwrap();
    assert!(!log.contains("COMMAND"), "{log}");
    let [_, containers, services, ports, sites] = found;
    assert_eq!(containers.content, None);
    assert_eq!(containers.failure.unwrap().gap, InventoryGap::NeedsRoot);
    assert_eq!(
        services.content,
        Some(InventoryContent::Services { items: None })
    );
    let ssh = |record: &InventoryRecord| match &record.content {
        Some(InventoryContent::Ports { items }) => {
            items.iter().find(|port| port.port == 22).cloned().unwrap()
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(ssh(&ports).program, None);
    let names = |record: &InventoryRecord| match &record.content {
        Some(InventoryContent::Sites { items, .. }) => items
            .iter()
            .map(|site| site.name.clone())
            .collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    assert_eq!(names(&sites), ["open.example"]);
    assert!(!sites.complete);

    let sites = part(&live, &user, InventoryPart::Sites, true);
    assert_eq!(names(&sites), ["closed.example", "open.example"]);
    assert!(sites.complete && sites.as_root);
    let ports = part(&live, &user, InventoryPart::Ports, true);
    assert!(ssh(&ports).program.is_some());

    let kept = part(&live, &user, InventoryPart::Sites, false);
    assert_eq!(names(&kept), ["closed.example", "open.example"]);
    assert_eq!(kept.failure.unwrap().gap, InventoryGap::NeedsRoot);
    let later = ssh(&part(&live, &user, InventoryPart::Ports, false));
    assert_eq!(later.program, ssh(&ports).program);
    assert_eq!(later.program_read_at, ports.read_at);
    docker
        .root
        .exec_ok("rm -r /etc/nginx /usr/sbin/nginx")
        .unwrap();
}

/// Настоящий Docker: образ, проект и имена из правил Traefik есть, а пароля из
/// переменной и из соседней метки нет ни в ответе, ни в базе.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_containers_are_kept_without_their_secrets() {
    let Some((live, id, _turn)) = docker_server() else {
        return;
    };
    sh(&live, &id, "docker run -d --name zz-db -e POSTGRES_PASSWORD=hunter2 --label com.docker.compose.project=shop --label 'traefik.http.routers.shop.rule=Host(`shop.example`)' --label 'traefik.http.middlewares.a.basicauth.users=admin:hunter3' alpine:3 sleep 600 && docker create --name zz-idle alpine:3 true");
    let record = part(&live, &id, InventoryPart::Containers, false);
    let saved: String = live
        .store
        .connection()
        .unwrap()
        .query_row(
            "SELECT group_concat(content || detail) FROM server_inventory",
            [],
            |row| row.get(0),
        )
        .unwrap();
    for text in [format!("{record:?}"), saved] {
        for secret in ["hunter2", "hunter3", "POSTGRES", "basicauth"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }
    let Some(InventoryContent::Containers { items: Some(items) }) = record.content else {
        panic!("{record:?}");
    };
    let of = |name: &str| items.iter().find(|item| item.name == name).unwrap();
    let base = of("zz-db");
    assert_eq!(
        (base.image.as_str(), base.project.as_deref()),
        ("alpine:3", Some("shop"))
    );
    assert_eq!(base.state, crate::models::ContainerState::Running);
    assert_eq!(base.sites, ["shop.example"]);
    assert_eq!(of("zz-idle").project, None);
    sh(&live, &id, "docker rm -f zz-db zz-idle");
}
