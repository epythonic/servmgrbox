//! Слежение за журналами на настоящих серверах: Alpine, Debian с systemd и сервер с
//! Docker. Серверы и запуск описаны в `remote_write::live_tests`.

use super::*;
use crate::app_error::Refusal;
use crate::container_runtime::live_tests::FakeDocker;
use crate::logs::{LogOrigin, LogRequest};
use crate::remote_write::live_tests::firewall_server_turn;
use crate::server_call::ServerCall;
use crate::ssh::live_tests::{docker_server, logind_server, systemd_server, Live};
use crate::ssh::with_client;
use crate::sudo::live_tests::PASSWORD;
use crate::tunnels::live_tests::{middleman, CUT, SILENT};
use serde_json::{json, Value};
use std::sync::Mutex;
use uuid::Uuid;

/// Открытый журнал и всё, что он сообщил.
struct Viewer {
    sessions: Followers,
    id: String,
    signals: mpsc::Receiver<LogSignal>,
    started: LogStreamStarted,
    text: String,
    dropped: u64,
    end: Option<SessionEnd>,
}

impl Viewer {
    /// Открывает журнал; `fields` — поля запроса поверх обычных.
    fn open(store: &Store, server: &str, fields: Value) -> Result<Self, LogReason> {
        let sessions = Followers::default();
        let (sender, signals) = mpsc::channel();
        let sender = Mutex::new(sender);
        let request = LogStreamRequest {
            session_id: Uuid::new_v4().to_string(),
            server_id: server.to_string(),
            log: wanted(fields),
        };
        let started = start(store, &sessions, &request, None, move |signal| {
            // Тест мог уже закончиться.
            let _ = sender.lock().unwrap().send(signal);
        })
        .map_err(|error| match LogFailure::of(&error) {
            Some(failure) => failure.reason,
            None => panic!("{error}"),
        })?;
        Ok(Self {
            sessions,
            id: request.session_id,
            signals,
            started,
            text: String::new(),
            dropped: 0,
            end: None,
        })
    }

    /// Принимает сообщения, пока условие не выполнится; не дольше `seconds`.
    fn until(&mut self, seconds: u64, done: impl Fn(&Self) -> bool) {
        let since = Instant::now();
        while !done(self) {
            let left = Duration::from_secs(seconds).saturating_sub(since.elapsed());
            match self.signals.recv_timeout(left) {
                Ok(LogSignal::Output { text, dropped }) => {
                    self.text.push_str(&text);
                    self.dropped += dropped;
                    shown(&self.sessions, &self.id);
                }
                Ok(LogSignal::Ended(end)) => self.end = Some(end),
                Err(_) => panic!("no answer; the log is {:?}", self.text),
            }
        }
    }

    /// Ждёт этот текст.
    fn see(&mut self, text: &str) {
        self.until(12, |viewer| viewer.text.contains(text));
    }

    /// Закрывает журнал и ждёт конца.
    fn close(&mut self) {
        self.sessions.close(&self.id);
        self.until(5, |viewer| viewer.end.is_some());
        assert_eq!(self.end, Some(SessionEnd::Closed));
    }
}

/// Запрос с этими полями поверх обычных.
fn wanted(fields: Value) -> LogRequest {
    let mut request = json!({ "lines": 100, "since": null, "level": null });
    request
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    serde_json::from_value(request).unwrap()
}

/// Запрос файла.
fn file(path: &str) -> Value {
    json!({ "source": { "kind": "file", "path": path } })
}

/// Команда на сервере по другому соединению; её вывод без пробелов по краям.
fn sh(live: &Live, server: &str, command: &str) -> String {
    with_client(&ServerCall::new(&live.store, server), |client, _| {
        client.exec_ok(command)
    })
    .unwrap()
    .trim()
    .to_string()
}

/// Ждёт, пока на сервере не останется процессов с этим словом в командной строке.
fn await_no_reader(live: &Live, server: &str, word: &str) {
    // Буква в скобках не даёт поиску найти самого себя.
    let (first, rest) = word.split_at(1);
    let pattern = format!("[{first}]{rest}");
    let since = Instant::now();
    loop {
        let found = sh(
            live,
            server,
            &format!("for f in /proc/[0-9]*/cmdline; do tr '\\0' ' ' < $f 2>/dev/null | grep -- '{pattern}'; done; true"),
        );
        if found.is_empty() {
            return;
        }
        assert!(
            since.elapsed() < Duration::from_secs(8),
            "still there: {found}"
        );
        thread::sleep(Duration::from_millis(200));
    }
}

/// Файл: последние строки, новые, ротация. Закрытый файл читается от root и под sudo
/// с паролем. Молчащее чтение не остаётся на сервере после закрытия.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_file_is_followed_and_nothing_is_left() {
    let _turn = firewall_server_turn();
    let live = Live::new();
    let root = live.trusted_server_as(2224, "root").id;
    let path = "/var/log/dock live.log";
    sh(
        &live,
        &root,
        &format!("seq 1 20 > '{path}'; chmod 600 '{path}'"),
    );
    for user in ["root", "fwadmin"] {
        let server = live.trusted_server_as(2224, user).id;
        let mut log = Viewer::open(
            &live.store,
            &server,
            json!({ "source": { "kind": "file", "path": path }, "lines": 2 }),
        )
        .unwrap();
        log.see("19\n20\n");
        assert!(!log.text.contains("18"));
        assert_eq!(
            log.started.origin,
            LogOrigin::File {
                path: path.to_string()
            }
        );
        let word = format!("новая-{user}");
        sh(&live, &root, &format!("echo {word} >> '{path}'"));
        log.see(&word);
        sh(
            &live,
            &root,
            &format!("mv '{path}' '{path}.1'; echo after-{user} > '{path}'"),
        );
        log.see(&format!("after-{user}"));
        log.close();
        await_no_reader(&live, &root, "dock live.log");
        sh(&live, &root, &format!("seq 1 20 > '{path}'"));
    }
    sh(&live, &root, &format!("rm '{path}' '{path}.1'"));
    let missing = Viewer::open(&live.store, &root, file(path)).err();
    assert_eq!(missing, Some(LogReason::NotFound));
    let folder = Viewer::open(&live.store, &root, file("/var/log")).err();
    assert_eq!(folder, Some(LogReason::NotAFile));
}

/// Под sudo с паролем чтение тоже заканчивается, а без пароля отказ называет
/// причину.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_closed_file_needs_the_sudo_password() {
    let _turn = firewall_server_turn();
    let live = Live::new();
    let root = live.trusted_server_as(2224, "root").id;
    let path = "/var/log/dock-secret.log";
    sh(
        &live,
        &root,
        &format!("echo hidden > {path}; chmod 600 {path}"),
    );
    let server = live.trusted_server_as(2224, "fwpass");
    let mut log = Viewer::open(&live.store, &server.id, file(path)).unwrap();
    log.see("hidden");
    log.close();
    await_no_reader(&live, &root, "dock-secret.log");
    let without = crate::storage::tests::save(
        &live.store,
        &crate::storage::tests::server(json!({
            "name": "no sudo password", "host": "127.0.0.1", "username": "fwpass",
            "port": 2224, "password": PASSWORD,
        })),
    );
    let refusal = Viewer::open(&live.store, &without.id, file(path)).err();
    assert_eq!(refusal, Some(LogReason::PasswordMissing));
    sh(&live, &root, &format!("rm {path}"));
}

/// Журнал проекта читается с правами среды: у пользователя соединения самой
/// программы Compose может не быть.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_compose_log_is_read_with_the_rights_of_the_runtime() {
    let _turn = firewall_server_turn();
    let mut docker = FakeDocker::install();
    docker.mode("hidden");
    let live = Live::new();
    let server = live.trusted_server_as(2224, "fwpass").id;
    let fields =
        json!({ "source": { "kind": "compose", "project": "shop", "service": null }, "lines": 5 });
    let mut log = Viewer::open(&live.store, &server, fields).unwrap();
    // Подставная программа журнала не печатает: важно, кто её вызвал.
    log.until(12, |log| log.end.is_some());
    assert_eq!(
        docker.calls(" logs "),
        ["root compose -p shop logs --follow --tail 5"]
    );
}

/// Молчащая связь замечена, и чтение на сервере заканчивается само.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_lost_connection_ends_the_reader() {
    let live = Live::new();
    let direct = live.trusted_server(2221).id;
    sh(&live, &direct, "echo quiet > /tmp/dock-lost.log");
    let wire = middleman(2221);
    let server = live.trusted_server(wire.port).id;
    let mut log = Viewer::open(&live.store, &server, file("/tmp/dock-lost.log")).unwrap();
    log.see("quiet");
    wire.set(SILENT);
    log.until(40, |log| log.end.is_some());
    assert!(matches!(log.end, Some(SessionEnd::Lost { .. })));
    // О пропавшей сети сервер узнаёт сам; здесь её закрывает посредник.
    wire.set(CUT);
    await_no_reader(&live, &direct, "dock-lost.log");
    sh(&live, &direct, "rm /tmp/dock-lost.log");
}

/// Журнал systemd: записи службы, уровень из самой записи, а не из её слов.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_journal_is_followed_with_its_filters() {
    let (live, server, _turn) = systemd_server();
    let mark = Uuid::new_v4().simple().to_string();
    let say = |words: &str, level: &str| {
        sh(
            &live,
            &server,
            &format!("echo '{words} {mark}' | systemd-cat -t dock -p {level}; journalctl --sync"),
        );
    };
    say("0 errors", "info");
    let mut errors = Viewer::open(
        &live.store,
        &server,
        json!({ "source": { "kind": "system" }, "level": "error", "since": "hour" }),
    )
    .unwrap();
    assert_eq!(errors.started.origin, LogOrigin::Journal);
    assert!(!errors.started.partial);
    let mut unit = Viewer::open(
        &live.store,
        &server,
        json!({ "source": { "kind": "service", "name": "zz-failed.service" }, "since": "today" }),
    )
    .unwrap();
    say("broken", "err");
    errors.see(&format!("broken {mark}"));
    assert!(!errors.text.contains(&format!("0 errors {mark}")));
    errors.close();
    assert!(!unit.text.contains(&mark));
    unit.close();
    await_no_reader(&live, &server, "journalctl -q -f");
}

/// Полнота журнала: root и sudo видят всё, участник группы — тоже, а пользователю без
/// прав сказано, что видны только его записи.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_partial_journal_is_called_partial() {
    let Some((live, _, _turn)) = logind_server() else {
        return;
    };
    let root = live.trusted_server_as(2228, "root").id;
    // Упавший тест мог оставить пользователя в группе.
    let leave = "gpasswd -d plain systemd-journal 2>/dev/null; true";
    sh(&live, &root, leave);
    let open = |user: &str| {
        let server = live.trusted_server_as(2228, user).id;
        Viewer::open(
            &live.store,
            &server,
            json!({ "source": { "kind": "service", "name": "ssh.service" }, "lines": 5 }),
        )
        .unwrap()
    };
    for user in ["root", "fwadmin"] {
        let mut log = open(user);
        assert!(!log.started.partial, "{user}");
        log.until(12, |log| !log.text.is_empty());
        log.close();
    }
    // То же в сведениях о службе; без просьбы журнал от root не читается.
    let details = |user: &str, whole: bool| {
        let server = live.trusted_server_as(2228, user).id;
        crate::services::read_service(&ServerCall::new(&live.store, &server), "ssh.service", whole)
            .unwrap()
    };
    let of_sudo = details("fwadmin", true);
    assert!(!of_sudo.journal_partial && !of_sudo.journal.unwrap().is_empty());
    assert!(details("fwadmin", false).journal_partial);
    let of_plain = details("plain", true);
    assert!(of_plain.journal_partial && of_plain.journal.unwrap().is_empty());
    let mut own = open("plain");
    assert!(own.started.partial);
    own.close();
    sh(&live, &root, "usermod -aG systemd-journal plain");
    let mut member = open("plain");
    let full = !member.started.partial;
    member.close();
    sh(&live, &root, leave);
    assert!(full);
    await_no_reader(&live, &root, "journalctl -q -f");
}

/// Alpine: память `syslogd`, его файл и ни того, ни другого.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_log_of_syslogd_is_followed() {
    let live = Live::new();
    let server = live.trusted_server(2223).id;
    let system = || json!({ "source": { "kind": "system" }, "lines": 2 });
    sh(
        &live,
        &server,
        "killall syslogd 2>/dev/null; rm -f /var/log/messages; true",
    );
    assert_eq!(
        Viewer::open(&live.store, &server, system()).err(),
        Some(LogReason::NoSystemLog)
    );
    sh(
        &live,
        &server,
        "syslogd -C64; for i in 1 2 3; do logger dock-$i; done; sleep 0.2",
    );
    let mut memory = Viewer::open(&live.store, &server, system()).unwrap();
    assert_eq!(memory.started.origin, LogOrigin::Buffer);
    memory.see("dock-3");
    assert!(memory.text.contains("dock-2") && !memory.text.contains("dock-1"));
    sh(&live, &server, "logger dock-later");
    memory.see("dock-later");
    memory.close();
    await_no_reader(&live, &server, "logread");
    sh(
        &live,
        &server,
        "killall syslogd; sleep 0.3; syslogd; sleep 0.2; logger dock-file; sleep 0.2",
    );
    let mut messages = Viewer::open(&live.store, &server, system()).unwrap();
    messages.see("dock-file");
    assert!(matches!(messages.started.origin, LogOrigin::File { .. }));
    messages.close();
    sh(&live, &server, "killall syslogd; rm -f /var/log/messages");
}

/// Больше предела: остаётся конец, а отброшенные строки сосчитаны.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_end_of_a_big_log_is_kept() {
    let live = Live::new();
    let server = live.trusted_server(2222).id;
    sh(
        &live,
        &server,
        "awk 'BEGIN { for (i = 1; i <= 5000; i++) printf \"%d %01000d\\n\", i, 0 }' > /tmp/dock-big.log",
    );
    let mut fields = file("/tmp/dock-big.log");
    fields["lines"] = json!(5000);
    let mut log = Viewer::open(&live.store, &server, fields).unwrap();
    log.see("\n5000 ");
    log.close();
    let lines = u64::try_from(log.text.lines().count()).unwrap();
    assert_eq!(lines + log.dropped, 5000);
    sh(&live, &server, "rm /tmp/dock-big.log");
}

/// Контейнер, файл внутри него и проект Compose; после закрытия в контейнере ничего
/// не остаётся.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_docker_logs_are_followed() {
    let Some((live, server, _turn)) = docker_server() else {
        return;
    };
    sh(
        &live,
        &server,
        "docker run -d --init --name talker alpine:3 sh -c 'echo first; echo hidden > /tmp/dock.log; chmod 600 /tmp/dock.log; while [ ! -e /tmp/go ]; do sleep 0.1; done; echo second >&2; exec sleep 600'; docker run --name done alpine:3 echo finished; docker run -d --name shut --user 1000 alpine:3 sleep 600",
    );
    let container =
        |name: &str| json!({ "source": { "kind": "container", "name": name }, "since": "today" });
    let mut log = Viewer::open(&live.store, &server, container("talker")).unwrap();
    assert_eq!(log.started.origin, LogOrigin::Program);
    log.see("first");
    sh(&live, &server, "docker exec talker touch /tmp/go");
    log.see("second");
    log.close();
    let mut done = Viewer::open(&live.store, &server, container("done")).unwrap();
    done.until(12, |log| log.end.is_some());
    assert_eq!(done.end, Some(SessionEnd::Exited { status: Some(0) }));
    assert!(done.text.contains("finished"));

    let inside = |name: &str, path: &str| json!({ "source": { "kind": "file", "path": path, "container": name } });
    let mut file = Viewer::open(&live.store, &server, inside("talker", "/tmp/dock.log")).unwrap();
    file.see("hidden");
    sh(
        &live,
        &server,
        "docker exec talker sh -c 'echo more >> /tmp/dock.log'",
    );
    file.see("more");
    file.close();
    await_no_reader(&live, &server, "-F -- /tmp/dock.log");
    let refusal = |fields: Value| Viewer::open(&live.store, &server, fields).err();
    assert_eq!(
        refusal(inside("talker", "/tmp/no.log")),
        Some(LogReason::NotFound)
    );
    assert_eq!(refusal(inside("done", "/x")), Some(LogReason::NotRunning));
    assert_eq!(refusal(container("nobody")), Some(LogReason::NotFound));

    sh(
        &live,
        &server,
        "mkdir -p /data/dock && cd /data/dock && printf 'services:\\n  one:\\n    image: alpine:3\\n    command: sh -c \"echo from-one; sleep 600\"\\n    stop_grace_period: 0s\\n  two:\\n    image: alpine:3\\n    command: sh -c \"echo from-two; sleep 600\"\\n    stop_grace_period: 0s\\n' > compose.yml && docker compose -p dock up -d",
    );
    let project = |service: Value| json!({ "source": { "kind": "compose", "project": "dock", "service": service } });
    let mut both = Viewer::open(&live.store, &server, project(Value::Null)).unwrap();
    both.until(12, |log| {
        log.text.contains("from-one") && log.text.contains("from-two")
    });
    both.close();
    let mut one = Viewer::open(&live.store, &server, project(json!("one"))).unwrap();
    one.see("from-one");
    one.close();
    assert!(!one.text.contains("from-two"));
    await_no_reader(&live, &server, "logs --follow");
    sh(
        &live,
        &server,
        "cd /data/dock && docker compose -p dock down; rm -r /data/dock; docker rm -f talker done shut",
    );
}
