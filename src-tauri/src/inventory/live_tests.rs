//! Опись на настоящих серверах. Серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::container_runtime::live_tests::FakeDocker;
use crate::inventory::VisitOutcome;
use crate::remote_write::live_tests::firewall_server_turn;
use crate::server_call::ServerCall;
use crate::ssh::live_tests::{docker_server, fw_server, systemd_server, Live};
use crate::ssh::{self, ConnectionStep};
use crate::AppError;
use serde_json::json;
use std::net::{TcpListener, TcpStream};
use std::time::Instant;

/// Все части описи в порядке, в котором их разбирают тесты.
const PARTS: [InventoryPart; 5] = [
    InventoryPart::System,
    InventoryPart::Containers,
    InventoryPart::Services,
    InventoryPart::Ports,
    InventoryPart::Sites,
];

/// Выполняет команду от пользователя соединения и возвращает её вывод.
fn sh(live: &Live, id: &str, command: &str) -> String {
    with_client(&ServerCall::new(&live.store, id), |client, _| {
        client.exec_ok(command)
    })
    .unwrap()
}

/// Читает часть описи и возвращает запись.
fn part(live: &Live, id: &str, part: InventoryPart, as_root: bool) -> InventoryRecord {
    let began = Instant::now();
    let record = read_part(&ServerCall::new(&live.store, id), part, as_root)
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
    assert_eq!(base.state, crate::container_items::ContainerState::Running);
    assert_eq!(base.sites, ["shop.example"]);
    assert_eq!(of("zz-idle").project, None);
    sh(&live, &id, "docker rm -f zz-db zz-idle");
}

/// Сохраняет сервер на этом порту `sbx-alpine-fw`; ключ сервера не записан.
fn server_on(live: &Live, port: u16, password: &str, jump: Option<&str>) -> String {
    let draft = crate::storage::tests::server(json!({
        "name": format!("port {port}"), "host": "127.0.0.1", "username": "root",
        "port": port, "password": password, "jumpHostId": jump,
    }));
    crate::storage::tests::save(&live.store, &draft).id
}

/// Новый пароль сервера, как из формы.
fn change_password(live: &Live, id: &str, password: &str) {
    let server = live.store.get_server(id).unwrap();
    let mut draft = crate::storage::tests::server(json!({
        "name": server.name, "host": server.host, "username": server.username,
        "port": server.port, "password": password, "jumpHostId": server.jump_host_id,
    }));
    (draft.id, draft.is_new) = (id.to_string(), false);
    crate::servers::save(&live.store, &draft).unwrap();
}

/// Визит читает всё и уходит: ни соединения, ни времени подключения, ни сеанса на
/// сервере после него нет, в том числе за промежуточным. Открытый пользователем
/// сервер читается по его соединению и остаётся открытым.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_visit_leaves_nothing_behind() {
    const VISITED: u16 = 2321;
    let _turn = firewall_server_turn();
    let mut root = SshClient::connect_for_tests("127.0.0.1:2224", "root", "servmgrbox123").unwrap();
    root.exec_ok(&format!(
        "rm -f /tmp/sbx-visit.log; /usr/sbin/sshd -p {VISITED} -E /tmp/sbx-visit.log -o ListenAddress=127.0.0.1 -o PidFile=/run/sbx-visit.pid -o PerSourcePenalties=no"
    ))
    .unwrap();
    let live = Live::new();
    let gate = live.trusted_server(2224);
    live.write(
        &[2224, VISITED]
            .map(|port| live.real_line(&format!("[127.0.0.1]:{port}"), 2224, "ssh-ed25519")),
    );
    let behind = server_on(&live, VISITED, "servmgrbox123", Some(&gate.id));
    let began = Instant::now();
    let outcome = visit::visit(&ServerCall::new(&live.store, &behind), false).unwrap();
    eprintln!("a visit through a gate took {:?}", began.elapsed());
    let VisitOutcome::Read { records } = &outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(records.len(), PARTS.len());
    assert!(records.iter().all(|record| record.failure.is_none()));
    assert_eq!(records::list(&live.store).unwrap().len(), PARTS.len());
    let servers = live.store.list_servers().unwrap();
    for server in &servers {
        assert_eq!(server.last_connected_at, None);
        assert!(!ssh::visit::is_open(server));
    }
    let left = root
        .exec_ok(&format!(
            "for i in $(seq 1 30); do n=$(netstat -tn | grep ESTABLISHED | grep -c ':{VISITED} '); [ $n = 0 ] && break; sleep 0.1; done; echo $n; grep -c '^Accepted ' /tmp/sbx-visit.log"
        ))
        .unwrap();
    assert_eq!(left.split_whitespace().collect::<Vec<_>>(), ["0", "1"]);

    let connected = crate::overview::connect(&ServerCall::new(&live.store, &behind));
    assert!(connected.is_ok(), "{:?}", connected.err());
    let outcome = visit::visit(&ServerCall::new(&live.store, &behind), false).unwrap();
    assert!(matches!(outcome, VisitOutcome::Read { records } if records.len() == PARTS.len()));
    let server = live.store.get_server(&behind).unwrap();
    assert!(ssh::visit::is_open(&server));
    let logins = root
        .exec_ok("grep -c '^Accepted ' /tmp/sbx-visit.log")
        .unwrap();
    assert_eq!(logins.trim(), "2", "the open connection was used");
    // Соединение пользователя оборвалось: в плане сервер открыт, поэтому обход не
    // входит заново, а следующий план об обрыве уже знает.
    sh(
        &live,
        &behind,
        "p=$PPID; setsid sh -c \"sleep 0.3; kill -9 $p\" >/dev/null 2>&1 </dev/null &",
    );
    std::thread::sleep(Duration::from_millis(800));
    assert!(ssh::visit::is_open(&server), "the cache does not know yet");
    let outcome = visit::visit(&ServerCall::new(&live.store, &behind), true).unwrap();
    assert_eq!(outcome, VisitOutcome::Disconnected);
    assert!(!ssh::visit::is_open(&server));
    let logins = root
        .exec_ok("grep -c '^Accepted ' /tmp/sbx-visit.log")
        .unwrap();
    assert_eq!(logins.trim(), "2", "a lost connection is not opened again");
    ssh::disconnect_server(&behind);
    root.exec_ok("kill $(cat /run/sbx-visit.pid); rm -f /tmp/sbx-visit.log")
        .unwrap();
}

/// Незнакомый и изменившийся ключ — итоги: `known_hosts` остаётся прежним, а вход
/// не начинается. Ключ промежуточного назван его именем.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_visit_does_not_decide_about_host_keys() {
    let live = Live::new();
    let gate = server_on(&live, 2222, "servmgrbox123", None);
    let behind = server_on(&live, 22, "servmgrbox123", Some(&gate));
    let question = |changed| VisitOutcome::HostKey {
        server_id: gate.clone(),
        changed,
    };
    live.write(&[]);
    for id in [&gate, &behind] {
        assert_eq!(
            visit::visit(&ServerCall::new(&live.store, id), false).unwrap(),
            question(false)
        );
    }
    let foreign = [live.real_line("[127.0.0.1]:2222", 2221, "ssh-ed25519")];
    live.write(&foreign);
    assert_eq!(
        visit::visit(&ServerCall::new(&live.store, &gate), false).unwrap(),
        question(true)
    );
    let path = live.store.known_hosts_path().unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), foreign.join("\n"));
    assert_eq!(visits::list(&live.store).unwrap().len(), 2);
}

/// Неверный пароль даёт серверу одну неудачу на два обхода, новый пароль снимает
/// отметку, а способ входа, которого сервер не принимает, её не ставит. За тем, кто
/// отклонил вход, никого не тревожат.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_rejected_visit_is_not_repeated() {
    const PASSWORDS: u16 = 2322;
    const KEYS_ONLY: u16 = 2323;
    let _turn = firewall_server_turn();
    let mut root = SshClient::connect_for_tests("127.0.0.1:2224", "root", "servmgrbox123").unwrap();
    for (port, options) in [
        (PASSWORDS, "-o KbdInteractiveAuthentication=no"),
        (
            KEYS_ONLY,
            "-o PasswordAuthentication=no -o KbdInteractiveAuthentication=no",
        ),
    ] {
        root.exec_ok(&format!(
            "rm -f /tmp/sbx-{port}.log; /usr/sbin/sshd -p {port} -E /tmp/sbx-{port}.log -o ListenAddress=127.0.0.1 -o PidFile=/run/sbx-{port}.pid -o PerSourcePenalties=no -o LogLevel=VERBOSE {options}"
        ))
        .unwrap();
    }
    let live = Live::new();
    let gate = live.trusted_server(2224);
    live.write(
        &[2224, PASSWORDS, KEYS_ONLY]
            .map(|port| live.real_line(&format!("[127.0.0.1]:{port}"), 2224, "ssh-ed25519")),
    );
    let wrong = server_on(&live, PASSWORDS, "wrong", Some(&gate.id));
    let next = server_on(&live, 22, "servmgrbox123", Some(&wrong));
    let unsuitable = server_on(&live, KEYS_ONLY, "servmgrbox123", Some(&gate.id));
    let visit = |id: &str| visit::visit(&ServerCall::new(&live.store, id), false).unwrap();
    let rejected_by = |id: &str| VisitOutcome::RejectedBefore {
        server_id: id.to_string(),
    };

    let first = visit(&next);
    assert!(
        matches!(&first, VisitOutcome::Failed { failure } if failure.step == ConnectionStep::Authentication && failure.server_id == wrong && failure.counted),
        "{first:?}"
    );
    assert_eq!(visit(&wrong), rejected_by(&wrong));
    assert_eq!(visit(&next), rejected_by(&wrong));
    for _ in 0..2 {
        let outcome = visit(&unsuitable);
        assert!(
            matches!(&outcome, VisitOutcome::Failed { failure } if !failure.counted),
            "{outcome:?}"
        );
    }
    let mut failures = |port: u16| {
        root.exec_ok(&format!(
            "sleep 0.3; grep -c '^Failed ' /tmp/sbx-{port}.log || true"
        ))
        .unwrap()
        .trim()
        .to_string()
    };
    assert_eq!([PASSWORDS, KEYS_ONLY].map(&mut failures), ["1", "0"]);

    change_password(&live, &wrong, "servmgrbox123");
    let outcome = visit(&wrong);
    assert!(matches!(outcome, VisitOutcome::Read { .. }), "{outcome:?}");
    assert_eq!(failures(PASSWORDS), "1");
    root.exec_ok(&format!(
        "kill $(cat /run/sbx-{PASSWORDS}.pid /run/sbx-{KEYS_ONLY}.pid); rm -f /tmp/sbx-{PASSWORDS}.log /tmp/sbx-{KEYS_ONLY}.log"
    ))
    .unwrap();
}

/// Сервер, который принял соединение и замолчал, отпускают в срок, а отмена
/// действует сразу. Отметки об отказе не остаётся.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_silent_server_does_not_hold_the_visit() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let taken: Vec<TcpStream> = listener.incoming().flatten().collect();
        drop(taken);
    });
    let live = Live::new();
    live.write(&[]);
    let id = server_on(&live, port, "servmgrbox123", None);
    let began = Instant::now();
    let outcome = visit::visit_within(
        &ServerCall::new(&live.store, &id),
        false,
        Duration::from_millis(1500),
    )
    .unwrap();
    assert!(
        matches!(&outcome, VisitOutcome::Failed { failure } if failure.step == ConnectionStep::Timeout),
        "{outcome:?}"
    );
    assert!(began.elapsed() < Duration::from_secs(3));
    let canceller = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(500));
        ssh::cancel_operation("live-visit");
    });
    let began = Instant::now();
    let stopped = visit::visit(
        &ServerCall::new(&live.store, &id).within("live-visit"),
        false,
    );
    assert_eq!(stopped, Err(AppError::CANCELLED));
    assert!(began.elapsed() < Duration::from_secs(3));
    canceller.join().unwrap();
    assert!(visits::rejected(&live.store).unwrap().is_empty());
}

/// Сервер замолчал посреди чтения: прочитанное сохранено, остальному названа
/// причина, и визит кончился в срок.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_visit_keeps_what_it_has_read() {
    let _turn = firewall_server_turn();
    let mut docker = FakeDocker::install();
    docker.mode("closed");
    docker
        .root
        .exec_ok("mkdir -p /etc/nginx; printf '#!/bin/sh\nsleep 30\n' > /usr/sbin/nginx; chmod 755 /usr/sbin/nginx")
        .unwrap();
    let (live, id) = fw_server();
    let began = Instant::now();
    let outcome = visit::visit_within(
        &ServerCall::new(&live.store, &id),
        false,
        Duration::from_secs(4),
    )
    .unwrap();
    assert!(began.elapsed() < Duration::from_secs(6));
    let VisitOutcome::Read { records } = outcome else {
        panic!("{outcome:?}");
    };
    let read: Vec<_> = records
        .iter()
        .filter(|record| record.failure.is_none())
        .map(|record| record.part)
        .collect();
    assert_eq!(read, [InventoryPart::System]);
    assert_eq!(records.len(), PARTS.len());
    docker
        .root
        .exec_ok("rm -r /etc/nginx /usr/sbin/nginx; pkill -f 'slee[p] 30' || true")
        .unwrap();
}

/// Агент промолчал ещё до подключения: сервер об этом не узнал, и отметки нет.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_silent_agent_is_not_a_rejection() {
    let folder = short_folder();
    let socket = folder.join("agent");
    let _silent = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let live = Live::new();
    let draft = crate::storage::tests::server(json!({
        "name": "agent", "host": "127.0.0.1", "username": "root", "port": 9,
        "authMethod": "agent", "agentPath": socket,
        "agentKey": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f k",
    }));
    let id = crate::storage::tests::save(&live.store, &draft).id;
    let outcome = visit::visit(&ServerCall::new(&live.store, &id), false).unwrap();
    assert!(
        matches!(&outcome, VisitOutcome::Failed { failure } if failure.step == ConnectionStep::AgentSilent && !failure.counted),
        "{outcome:?}"
    );
    assert!(visits::rejected(&live.store).unwrap().is_empty());
    std::fs::remove_dir_all(folder).unwrap();
}

/// Короткая папка для сокета: длинный путь система не принимает.
fn short_folder() -> std::path::PathBuf {
    let folder = std::path::PathBuf::from("/tmp").join(format!("sbx-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}
