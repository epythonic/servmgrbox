//! Туннели через настоящий sshd; серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::remote_write::live_tests::{firewall_server_turn, sh};
use crate::ssh::live_tests::Live;
use crate::ssh::ConnectionStep;
use crate::sudo::live_tests::root_client;
use crate::AppError;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::process::Command;

/// Запущенный туннель; останавливается вместе со значением.
struct Running {
    config: TunnelConfig,
    live: Live,
    /// Ответ на запуск.
    started: Result<TunnelReport, AppError>,
}

impl Running {
    /// Запускает туннель к `sbx-alpine-fw`. `target` — порт цели на
    /// `127.0.0.1` с той стороны, куда он ведёт.
    fn start(kind: TunnelKind, target: u16) -> Self {
        Self::start_on(kind, free_port(), target)
    }

    /// То же с заданным портом приёма.
    fn start_on(kind: TunnelKind, port: u16, target: u16) -> Self {
        Self::start_via(2224, kind, port, target)
    }

    /// То же через порт SSH на этом компьютере.
    fn start_via(ssh_port: u16, kind: TunnelKind, port: u16, target: u16) -> Self {
        let live = Live::new();
        let server = live.trusted_server(ssh_port);
        Self::start_at(live, &server.id, kind, "127.0.0.1", port, target)
    }

    /// То же к серверу из хранилища и с заданным адресом приёма.
    fn start_at(
        live: Live,
        server_id: &str,
        kind: TunnelKind,
        bind: &str,
        port: u16,
        target: u16,
    ) -> Self {
        let config = TunnelConfig {
            id: uuid::Uuid::new_v4().to_string(),
            server_id: server_id.to_string(),
            name: "test".to_string(),
            kind,
            bind_host: bind.to_string(),
            bind_port: port,
            target_host: "127.0.0.1".to_string(),
            target_port: target,
        };
        let started = start(&live.store, config.clone(), &Cancellation::default());
        Self {
            config,
            live,
            started,
        }
    }

    /// Порт приёма.
    fn port(&self) -> u16 {
        self.config.bind_port
    }

    /// Текущее состояние.
    fn state(&self) -> TunnelState {
        states(std::slice::from_ref(&self.config)).remove(0).state
    }

    /// Работает ли туннель.
    fn is_running(&self) -> bool {
        matches!(self.state(), TunnelState::Running { .. })
    }

    /// Причина, по которой туннель не работает.
    fn failure(&self) -> TunnelFailure {
        match self.state() {
            TunnelState::Failed { failure } => failure,
            other => panic!("the tunnel has not failed: {other:?}"),
        }
    }

    /// Ждёт состояния, но не дольше `seconds`; возвращает, сколько ждал.
    fn wait_for(&self, seconds: u64, what: &str, done: impl Fn(&TunnelState) -> bool) -> Duration {
        let since = Instant::now();
        while !done(&self.state()) {
            assert!(
                since.elapsed() < Duration::from_secs(seconds),
                "no {what}: {:?}",
                self.state()
            );
            thread::sleep(Duration::from_millis(50));
        }
        since.elapsed()
    }

    /// Подключается к порту на этом компьютере. Туннель уже запущен, поэтому
    /// порт обязан отвечать сразу.
    fn connect(&self) -> TcpStream {
        assert!(self.is_running(), "{:?}", self.state());
        let stream = TcpStream::connect(("127.0.0.1", self.port())).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        stream
    }

    /// Меняет сохранённый пароль на неверный: следующий вход сервер отклонит.
    fn spoil_password(&self, ssh_port: u16) {
        let draft = crate::storage::tests::server(serde_json::json!({
            "id": self.config.server_id, "name": "server", "host": "127.0.0.1", "username": "root",
            "port": ssh_port, "password": "wrong",
        }));
        crate::storage::tests::save(&self.live.store, &draft);
    }

    /// Всё, что ответила цель.
    fn answer(&self) -> std::io::Result<String> {
        let mut text = String::new();
        self.connect().read_to_string(&mut text)?;
        Ok(text.trim().to_string())
    }

    /// Запрос через прокси. Возвращает ответ и ошибку `curl`.
    fn curl(&self, url: &str) -> (String, String) {
        let output = Command::new("curl")
            .args(["-sS", "-m", "20", "--http0.9", "--socks5-hostname"])
            .arg(format!("127.0.0.1:{}", self.port()))
            .arg(url)
            .output()
            .unwrap();
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_string();
        (text(&output.stdout), text(&output.stderr))
    }
}

impl Drop for Running {
    /// Останавливает туннель.
    fn drop(&mut self) {
        let _ = stop(&self.config.id);
    }
}

/// Свободный порт этого компьютера.
fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// Посредник перед `sbx-alpine-fw`. Пока поднят `frozen`, он не принимает
/// данные от приложения, и отправка упирается в полный буфер. Возвращает
/// свой порт.
pub(crate) fn freezable_link(frozen: Arc<AtomicBool>) -> u16 {
    /// Копирует данные в одну сторону, пока её не закроют.
    fn copy(mut from: TcpStream, mut to: TcpStream, frozen: &AtomicBool) {
        let mut chunk = [0; 4096];
        loop {
            while frozen.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(10));
            }
            match from.read(&mut chunk) {
                Ok(size) if size > 0 && to.write_all(&chunk[..size]).is_ok() => {}
                _ => break,
            }
        }
        let _ = to.shutdown(Shutdown::Both);
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for app in listener.incoming().flatten() {
            let server = TcpStream::connect("127.0.0.1:2224").unwrap();
            let (app_out, server_out) = (app.try_clone().unwrap(), server.try_clone().unwrap());
            let frozen = frozen.clone();
            thread::spawn(move || copy(app, server, &frozen));
            thread::spawn(move || copy(server_out, app_out, &AtomicBool::new(false)));
        }
    });
    port
}

/// Запускает на сервере службу, которая дочитывает запрос до конца и
/// только потом отвечает его размером; возвращает её порт.
fn counting_service(root: &mut SshClient) -> u16 {
    let port = 18080;
    sh(root, "pkill -f '[n]c -lk' || true");
    sh(
        root,
        &format!("nc -lk -p {port} -s 127.0.0.1 -e sh -c 'n=$(wc -c); sleep 1; echo got $n' >/dev/null 2>&1 & sleep 0.3"),
    );
    port
}

/// Локальный туннель передаёт ответ целиком, даже если клиент закончил
/// отправку раньше, чем цель ответила.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_local_tunnel_delivers_the_answer_after_a_half_close() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let tunnel = Running::start(TunnelKind::Local, counting_service(&mut root));
    let mut client = tunnel.connect();
    // Больше буфера туннеля: проверяется и передача по частям.
    client.write_all(&vec![7; 1024 * 1024]).unwrap();
    client.shutdown(Shutdown::Write).unwrap();
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    assert_eq!(answer.trim(), "got 1048576");
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}

/// Прокси SOCKS5 передаёт запросы, отвечает об отказе цели, и молчащий
/// клиент ему не мешает.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_socks_proxy_serves_clients_independently() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    sh(&mut root, "pkill -f '[n]c -lk' || true");
    sh(
        &mut root,
        "nc -lk -p 18081 -s 127.0.0.1 -e sh -c 'read -r line; printf \"HTTP/1.0 200 OK\r\n\r\nhello\"' >/dev/null 2>&1 & sleep 0.3",
    );
    let tunnel = Running::start(TunnelKind::Socks, 0);
    let _silent = tunnel.connect();
    for _ in 0..3 {
        let started = Instant::now();
        assert_eq!(
            tunnel.curl("http://localhost:18081/"),
            ("hello".to_string(), String::new())
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }
    let (_, error) = tunnel.curl("http://localhost:9/");
    assert!(error.contains("(97)") && error.contains("(5)"), "{error}");
    assert_eq!(tunnel.curl("http://localhost:18081/").0, "hello");
    assert!(tunnel.is_running());
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}

/// Обратный туннель принимает несколько соединений сразу, не теряет ответ
/// после конца отправки и освобождает порт сервера.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_remote_tunnel_answers_and_frees_its_port() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    let target_port = target.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut client in target.incoming().flatten() {
            thread::spawn(move || {
                let mut request = String::new();
                client.read_to_string(&mut request).unwrap();
                thread::sleep(Duration::from_millis(500));
                write!(client, "you said {}", request.trim()).unwrap();
            });
        }
    });
    let tunnel = Running::start_on(TunnelKind::Remote, 18082, target_port);
    let listening = "netstat -tln | grep -c '127.0.0.1:18082 ' || true";
    let wait_for = |root: &mut SshClient, count: &str| {
        (0..50).any(|_| {
            thread::sleep(Duration::from_millis(100));
            sh(root, listening) == count
        })
    };
    assert!(wait_for(&mut root, "1"), "{:?}", tunnel.state());
    let answers = sh(
        &mut root,
        "for i in 1 2 3; do (echo $i | nc -w 5 127.0.0.1 18082 > /tmp/tunnel-$i) & done; wait; for i in 1 2 3; do cat /tmp/tunnel-$i; echo; rm /tmp/tunnel-$i; done",
    );
    assert_eq!(answers, "you said 1\nyou said 2\nyou said 3");

    // Второй туннель на тот же порт сервер не разрешает, и причина видна.
    let second = Running::start_on(TunnelKind::Remote, 18082, target_port);
    assert_eq!(second.failure().reason, TunnelReason::RemoteRefused);

    assert!(tunnel.is_running());
    drop(tunnel);
    assert!(wait_for(&mut root, "0"), "the port is still taken");
}

/// Соединение, оборвавшееся посреди отправки, не останавливает остальные:
/// начатый пакет дописывается, хотя его данные уже никому не нужны.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_connection_broken_while_sending_does_not_block_the_others() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let frozen = Arc::new(AtomicBool::new(false));
    let target = TcpListener::bind("127.0.0.1:0").unwrap();
    let target_port = target.local_addr().unwrap().port();
    let link = frozen.clone();
    let target = thread::spawn(move || {
        // Первое соединение забивает замороженную связь и обрывается.
        let (mut first, _) = target.accept().unwrap();
        link.store(true, Ordering::SeqCst);
        first
            .set_write_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        while first.write_all(&[7; 64 * 1024]).is_ok() {}
        drop(first);
        // Второе отвечает как обычно.
        let (mut second, _) = target.accept().unwrap();
        let mut request = String::new();
        second.read_to_string(&mut request).unwrap();
        write!(second, "you said {}", request.trim()).unwrap();
    });
    let ssh_port = freezable_link(frozen.clone());
    let tunnel = Running::start_via(ssh_port, TunnelKind::Remote, 18083, target_port);
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(100));
        if sh(
            &mut root,
            "netstat -tln | grep -c '127.0.0.1:18083 ' || true",
        ) == "1"
        {
            break;
        }
    }
    // Данные с сервера, пришедшие после обрыва, показывают туннелю, что
    // цели больше нет, пока его пакет ещё не отправлен.
    sh(
        &mut root,
        "(for i in 1 2 3 4 5; do echo $i; sleep 1; done | nc 127.0.0.1 18083 >/dev/null 2>&1 &) ; sleep 5",
    );
    assert!(frozen.swap(false, Ordering::SeqCst), "never connected");
    assert_eq!(
        sh(&mut root, "echo hi | nc -w 8 127.0.0.1 18083"),
        "you said hi"
    );
    assert!(tunnel.is_running());
    target.join().unwrap();
}

/// Как посредник обращается со связью.
pub(crate) const PASSES: u8 = 0;
/// Данные не идут ни в одну сторону, но соединение не закрыто: так выглядит
/// выдернутый кабель.
pub(crate) const SILENT: u8 = 1;
/// Соединения закрыты, новые не принимаются: так выглядит перезагрузка.
pub(crate) const CUT: u8 = 2;
/// К серверу проходит 40 КБ в секунду: так выглядит узкий исходящий канал.
pub(crate) const NARROW: u8 = 3;
/// Новое соединение доходит до сервера через `LOGIN_DELAY`, прежние работают.
const LATE_LOGIN: u8 = 4;
/// Задержка нового соединения; больше срока, который туннель даёт цели.
const LOGIN_DELAY: Duration = Duration::from_secs(18);

/// Связь с сервером через посредника.
pub(crate) struct Wire {
    /// Порт посредника.
    pub(crate) port: u16,
    mood: Arc<std::sync::atomic::AtomicU8>,
    /// Сколько соединений он принял.
    accepted: Arc<AtomicUsize>,
}

impl Wire {
    /// Меняет обращение со связью.
    pub(crate) fn set(&self, mood: u8) {
        self.mood.store(mood, Ordering::SeqCst);
    }

    /// Сколько раз приложение подключалось к серверу.
    fn logins(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }
}

/// Посредник перед сервером, который умеет портить связь.
pub(crate) fn middleman(server_port: u16) -> Wire {
    /// Копирует данные в одну сторону, пока связь не оборвана.
    fn copy(
        mut from: TcpStream,
        mut to: TcpStream,
        mood: &std::sync::atomic::AtomicU8,
        to_server: bool,
    ) {
        from.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut chunk = [0; 32 * 1024];
        loop {
            let mut limit = chunk.len();
            match mood.load(Ordering::SeqCst) {
                CUT => break,
                SILENT => {
                    thread::sleep(Duration::from_millis(20));
                    continue;
                }
                NARROW if to_server => {
                    thread::sleep(Duration::from_millis(100));
                    limit = 4 * 1024;
                }
                _ => {}
            }
            match from.read(&mut chunk[..limit]) {
                Ok(0) => break,
                Ok(size) if to.write_all(&chunk[..size]).is_err() => break,
                Ok(_) => {}
                Err(error) if crate::ssh::exchange::is_not_ready(&error) => {}
                Err(_) => break,
            }
        }
        let _ = to.shutdown(Shutdown::Both);
        let _ = from.shutdown(Shutdown::Both);
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    // Маленький приёмный буфер: иначе система приложения копила бы мегабайты, и
    // узкой связь была бы только на вид.
    socket2::SockRef::from(&listener)
        .set_recv_buffer_size(16 * 1024)
        .unwrap();
    let wire = Wire {
        port: listener.local_addr().unwrap().port(),
        mood: Arc::new(std::sync::atomic::AtomicU8::new(PASSES)),
        accepted: Arc::new(AtomicUsize::new(0)),
    };
    let (mood, accepted) = (wire.mood.clone(), wire.accepted.clone());
    thread::spawn(move || {
        for app in listener.incoming().flatten() {
            let now = mood.load(Ordering::SeqCst);
            if now == CUT {
                continue;
            }
            accepted.fetch_add(1, Ordering::SeqCst);
            let mood = mood.clone();
            thread::spawn(move || {
                if now == LATE_LOGIN {
                    thread::sleep(LOGIN_DELAY);
                }
                let server = TcpStream::connect(("127.0.0.1", server_port)).unwrap();
                let (app_out, server_out) = (app.try_clone().unwrap(), server.try_clone().unwrap());
                let back = mood.clone();
                thread::spawn(move || copy(app, server, &mood, true));
                copy(server_out, app_out, &back, false);
            });
        }
    });
    wire
}

/// Занимает сеанс прокси секунды на три: адрес свободен в сети сервера, и тот
/// не сразу понимает, что соседа нет.
fn occupy(tunnel: &Running) -> (String, String) {
    tunnel.curl("http://172.17.255.250/")
}

/// Служба на сервере, которая здоровается с каждым; возвращает её порт.
fn greeting(root: &mut SshClient) -> u16 {
    sh(root, "pkill -f '[n]c -lk' || true");
    sh(
        root,
        "nc -lk -p 18081 -s 127.0.0.1 -e echo hello >/dev/null 2>&1 & sleep 0.3",
    );
    18081
}

/// Сорок соединений сразу обслужены, а входов на сервере — единицы: раньше
/// лишние входы отбрасывал sshd.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_many_connections_share_a_few_logins() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let tunnel = Running::start(TunnelKind::Local, greeting(&mut root));
    let sessions = "ps | grep -c '[s]shd-session: root@notty' || true";
    let before: usize = sh(&mut root, sessions).trim().parse().unwrap();
    thread::scope(|scope| {
        let answers: Vec<_> = (0..40).map(|_| scope.spawn(|| tunnel.answer())).collect();
        for answer in answers {
            assert_eq!(answer.join().unwrap().unwrap(), "hello");
        }
    });
    let after: usize = sh(&mut root, sessions).trim().parse().unwrap();
    assert!(after < before + sessions::MAX_LINKS, "{before} -> {after}");
    // Соединения закончились, и счёт это заметил.
    tunnel.wait_for(5, "empty count", |state| {
        matches!(state, TunnelState::Running { connections: 0, .. })
    });
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}

/// Адрес, который не отвечает, не задерживает другие цели прокси, а отказ
/// назван.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_silent_target_does_not_hold_the_others() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    greeting(&mut root);
    let tunnel = Running::start(TunnelKind::Socks, 1);
    thread::scope(|scope| {
        // Адреса для документации: ответа от них не будет.
        let silent: Vec<_> = (1..=3)
            .map(|last| {
                let tunnel = &tunnel;
                scope.spawn(move || tunnel.curl(&format!("http://192.0.2.{last}/")))
            })
            .collect();
        thread::sleep(Duration::from_millis(500));
        for _ in 0..5 {
            let since = Instant::now();
            assert_eq!(
                tunnel.curl("http://localhost:18081/"),
                ("hello".to_string(), String::new()),
                "{:?}",
                tunnel.state()
            );
            assert!(
                since.elapsed() < Duration::from_secs(3),
                "{:?}",
                since.elapsed()
            );
        }
        for answer in silent {
            assert!(!answer.join().unwrap().1.is_empty());
        }
    });
    tunnel.wait_for(3, "refusal", |state| {
        matches!(state, TunnelState::Running { last_refusal: Some(refusal), .. }
            if refusal.reason == TunnelRefusalReason::Silent && refusal.target.starts_with("192.0.2."))
    });
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}

/// Туннель, которым нельзя пользоваться, работающим не назван, и причина своя у
/// каждого случая.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_tunnel_that_cannot_work_says_why() {
    // Сервера по этому адресу нет.
    let live = Live::new();
    let profile = |port: u16, password: &str| {
        crate::storage::tests::server(serde_json::json!({
            "name": "server", "host": "127.0.0.1", "username": "root", "port": port, "password": password,
        }))
    };
    let gone = crate::storage::tests::save(&live.store, &profile(free_port(), "x"));
    let tunnel = Running::start_at(
        live,
        &gone.id,
        TunnelKind::Local,
        "127.0.0.1",
        free_port(),
        22,
    );
    let failure = tunnel.failure();
    assert_eq!(failure.reason, TunnelReason::Connection);
    assert_eq!(failure.connection.unwrap().step, ConnectionStep::Refused);

    // Незнакомый ключ — вопрос пользователю, а не состояние.
    let live = Live::new();
    let stranger = crate::storage::tests::save(&live.store, &profile(2224, "servmgrbox123"));
    let tunnel = Running::start_at(
        live,
        &stranger.id,
        TunnelKind::Local,
        "127.0.0.1",
        free_port(),
        22,
    );
    assert!(matches!(
        tunnel.started.as_ref().unwrap_err(),
        AppError::HostKeyUnknown(_)
    ));
    assert_eq!(tunnel.state(), TunnelState::Stopped);

    // Порт этого компьютера занят.
    let busy = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = busy.local_addr().unwrap().port();
    let tunnel = Running::start_on(TunnelKind::Local, port, 22);
    assert_eq!(tunnel.failure().reason, TunnelReason::PortBusy);

    // Пересылку запрещает sshd (`AllowTcpForwarding no`): туннель работает, а
    // соединение отклонено.
    let tunnel = Running::start_via(2221, TunnelKind::Local, free_port(), 22);
    let _ = tunnel.answer();
    tunnel.wait_for(5, "refusal", |state| {
        matches!(state, TunnelState::Running { last_refusal: Some(refusal), .. }
            if refusal.reason == TunnelRefusalReason::Forbidden)
    });
    let tunnel = Running::start_via(2221, TunnelKind::Remote, 18095, 22);
    assert_eq!(tunnel.failure().reason, TunnelReason::RemoteRefused);

    // Порт цели закрыт — на сервере и на этом компьютере.
    let _turn = firewall_server_turn();
    let tunnel = Running::start(TunnelKind::Local, 9);
    let _ = tunnel.answer();
    tunnel.wait_for(5, "refusal", |state| {
        matches!(state, TunnelState::Running { last_refusal: Some(refusal), .. }
            if refusal.reason == TunnelRefusalReason::Unreachable && refusal.target == "127.0.0.1:9")
    });
    let tunnel = Running::start_on(TunnelKind::Remote, 18096, free_port());
    sh(
        &mut root_client(),
        "echo x | nc -w 5 127.0.0.1 18096 || true",
    );
    tunnel.wait_for(5, "refusal", |state| {
        matches!(state, TunnelState::Running { last_refusal: Some(refusal), .. }
            if refusal.reason == TunnelRefusalReason::Local)
    });
}

/// Связь оборвалась и вернулась: туннель поднимается сам, порт этого компьютера
/// всё это время его. Обрыв без закрытия тоже замечен.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_tunnel_comes_back_after_the_connection() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let target = greeting(&mut root);
    let reconnecting = |state: &TunnelState| matches!(state, TunnelState::Reconnecting { .. });
    let running = |state: &TunnelState| matches!(state, TunnelState::Running { .. });
    for (kind, port) in [
        (TunnelKind::Local, free_port()),
        (TunnelKind::Remote, 18097),
    ] {
        let wire = middleman(2224);
        let tunnel = Running::start_via(wire.port, kind, port, target);
        assert!(tunnel.is_running(), "{:?}", tunnel.state());
        wire.set(CUT);
        let noticed = tunnel.wait_for(5, "loss", reconnecting);
        if kind == TunnelKind::Local {
            assert!(TcpListener::bind(("127.0.0.1", port)).is_err());
        }
        // Первая попытка не удаётся, вторая удаётся.
        thread::sleep(Duration::from_millis(1500));
        wire.set(PASSES);
        let returned = tunnel.wait_for(20, "return", running);
        println!("{kind:?}: a closed connection noticed in {noticed:?}, back in {returned:?}");
        if kind == TunnelKind::Local {
            assert_eq!(tunnel.answer().unwrap(), "hello");
        }
    }
    let wire = middleman(2224);
    let tunnel = Running::start_via(wire.port, TunnelKind::Local, free_port(), target);
    wire.set(SILENT);
    let noticed = tunnel.wait_for(45, "loss", reconnecting);
    println!("a silent connection noticed in {noticed:?}");
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}

/// После отклонённого входа туннель сам больше не пробует.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_rejected_login_ends_the_attempts() {
    let _turn = firewall_server_turn();
    let wire = middleman(2224);
    let tunnel = Running::start_via(wire.port, TunnelKind::Local, free_port(), 22);
    assert!(tunnel.is_running(), "{:?}", tunnel.state());
    tunnel.spoil_password(wire.port);
    wire.set(CUT);
    tunnel.wait_for(5, "loss", |state| {
        matches!(state, TunnelState::Reconnecting { .. })
    });
    wire.set(PASSES);
    tunnel.wait_for(20, "failure", |state| {
        matches!(state, TunnelState::Failed { .. })
    });
    assert_eq!(
        tunnel.failure().connection.unwrap().step,
        ConnectionStep::Authentication
    );
    // Порт свободен, и новых попыток нет.
    drop(TcpListener::bind(("127.0.0.1", tunnel.port())).unwrap());
    thread::sleep(Duration::from_secs(3));
    assert!(matches!(tunnel.state(), TunnelState::Failed { .. }));
}

/// Хранилище заперлось по простою, и связь оборвалась: туннель без мастер-пароля
/// не входит и говорит, что ждёт пользователя. Пока связь цела, запирание ему
/// не мешает.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_vault_locked_by_idleness_ends_the_attempts() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let target = greeting(&mut root);
    let wire = middleman(2224);
    let tunnel = Running::start_via(wire.port, TunnelKind::Local, free_port(), target);
    assert!(tunnel.is_running(), "{:?}", tunnel.state());
    let vault = tunnel.live.store.credentials();
    vault.set_idle_limit(Some(Duration::from_millis(1)));
    thread::sleep(Duration::from_millis(20));
    assert!(!vault.status().unlocked);
    assert_eq!(tunnel.answer().unwrap(), "hello");
    wire.set(CUT);
    tunnel.wait_for(5, "loss", |state| {
        matches!(state, TunnelState::Reconnecting { .. })
    });
    wire.set(PASSES);
    tunnel.wait_for(20, "failure", |state| {
        matches!(state, TunnelState::Failed { .. })
    });
    assert_eq!(tunnel.failure().reason, TunnelReason::NeedsUser);
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}

/// Перезапуск на том же порту удаётся каждый раз, `localhost` отвечает на обоих
/// адресах.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_tunnel_restarts_on_its_own_port() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let target = greeting(&mut root);
    let live = Live::new();
    let server = live.trusted_server(2224);
    let tunnel = Running::start_at(
        live,
        &server.id,
        TunnelKind::Local,
        "localhost",
        free_port(),
        target,
    );
    for _ in 0..20 {
        let report = start(
            &tunnel.live.store,
            tunnel.config.clone(),
            &Cancellation::default(),
        )
        .unwrap();
        assert!(
            matches!(report.state, TunnelState::Running { .. }),
            "{report:?}"
        );
    }
    assert_eq!(tunnel.answer().unwrap(), "hello");
    TcpStream::connect(("::1", tunnel.port())).unwrap();
    let remote = Running::start_on(TunnelKind::Remote, 18098, 22);
    for _ in 0..10 {
        let report = start(
            &remote.live.store,
            remote.config.clone(),
            &Cancellation::default(),
        )
        .unwrap();
        assert!(
            matches!(report.state, TunnelState::Running { .. }),
            "{report:?}"
        );
    }
    stop(&remote.config.id).unwrap();
    assert_eq!(
        sh(&mut root, "netstat -tln | grep -c :18098 || true").trim(),
        "0"
    );
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}

/// Экран узнаёт, где сервер слушает на самом деле. Шире запрошенного — отказ.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_remote_tunnel_tells_where_the_server_listens() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let listens = |tunnel: &Running| match tunnel.state() {
        TunnelState::Running {
            listens, narrowed, ..
        } => (listens.unwrap().join(" "), narrowed),
        other => panic!("{other:?}"),
    };
    let at = |ssh_port: u16, bind: &str, port: u16| {
        let live = Live::new();
        let server = live.trusted_server(ssh_port);
        Running::start_at(live, &server.id, TunnelKind::Remote, bind, port, 22)
    };
    // У этого сервера `GatewayPorts no`.
    assert_eq!(
        listens(&at(2224, "0.0.0.0", 18101)),
        ("127.0.0.1 ::1".to_string(), true)
    );
    assert_eq!(
        listens(&at(2224, "127.0.0.1", 18102)),
        ("127.0.0.1".to_string(), false)
    );
    // Ещё два sshd на том же сервере, до них ведут туннели. Оборванный прогон
    // мог оставить прежние.
    sh(&mut root, "pkill -f 'sshd -p 230[12]' || true");
    sh(
        &mut root,
        "for mode in clientspecified:2301 yes:2302; do /usr/sbin/sshd -p ${mode#*:} -o PidFile=/run/tunnel-${mode#*:}.pid -o GatewayPorts=${mode%:*}; done; sleep 0.5",
    );
    let chosen = Running::start(TunnelKind::Local, 2301);
    let always = Running::start(TunnelKind::Local, 2302);
    let (open, own) = (
        at(chosen.port(), "0.0.0.0", 18103),
        at(chosen.port(), "127.0.0.1", 18104),
    );
    assert_eq!(listens(&open), ("0.0.0.0".to_string(), false));
    assert_eq!(listens(&own), ("127.0.0.1".to_string(), false));
    let wider = at(always.port(), "127.0.0.1", 18105);
    assert_eq!(wider.failure().reason, TunnelReason::WiderThanAsked);
    // Просили один адрес сервера, а `GatewayPorts yes` открыл бы все.
    let own_address = sh(&mut root, "hostname -i").trim().to_string();
    let all = at(always.port(), &own_address, 18106);
    assert_eq!(all.failure().reason, TunnelReason::WiderThanAsked);
    assert_eq!(
        listens(&at(chosen.port(), &own_address, 18107)),
        (own_address, false)
    );
    assert_eq!(
        sh(&mut root, "netstat -tln | grep -cE ':1810[56]' || true").trim(),
        "0"
    );
    sh(
        &mut root,
        "for port in 2301 2302; do kill $(cat /run/tunnel-$port.pid); done",
    );
}

/// Дополнительный вход, который сервер отклонил, не повторяется: новые sshd
/// после неудачных попыток закрывают адрес на время.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_rejected_extra_login_is_not_repeated() {
    let _turn = firewall_server_turn();
    let wire = middleman(2224);
    let tunnel = Running::start_via(wire.port, TunnelKind::Socks, free_port(), 1);
    assert!(tunnel.is_running(), "{:?}", tunnel.state());
    let before = wire.logins();
    tunnel.spoil_password(wire.port);
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(14) {
        thread::scope(|scope| {
            scope.spawn(|| occupy(&tunnel));
            scope.spawn(|| occupy(&tunnel));
        });
    }
    assert_eq!(wire.logins(), before + 1, "only one rejected login");
    assert!(tunnel.is_running(), "{:?}", tunnel.state());
}

/// Имя с нулевым байтом — ошибка одного клиента, а не потеря связи.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_bad_name_breaks_nobody_else() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    greeting(&mut root);
    let wire = middleman(2224);
    let tunnel = Running::start_via(wire.port, TunnelKind::Socks, free_port(), 1);
    let before = wire.logins();
    for name in [&b"a\0b"[..], b"a b", b"a\nb"] {
        let mut client = tunnel.connect();
        client
            .write_all(&[&[5, 1, 0, 5, 1, 0, 3, name.len() as u8], name, &[0, 80]].concat())
            .unwrap();
        let mut answer = Vec::new();
        let _ = client.read_to_end(&mut answer);
        assert_eq!(answer.get(..4), Some(&[5, 0, 5, 1][..]), "{name:?}");
    }
    thread::sleep(Duration::from_millis(500));
    assert!(tunnel.is_running(), "{:?}", tunnel.state());
    assert_eq!(wire.logins(), before);
    assert_eq!(tunnel.curl("http://localhost:18081/").0, "hello");
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}

/// Пока дополнительный вход идёт долго, клиент берёт сеанс, который освободился.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_slow_extra_login_holds_nobody() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    greeting(&mut root);
    let wire = middleman(2224);
    let tunnel = Running::start_via(wire.port, TunnelKind::Socks, free_port(), 1);
    wire.set(LATE_LOGIN);
    thread::scope(|scope| {
        scope.spawn(|| occupy(&tunnel));
        thread::sleep(Duration::from_millis(300));
        let since = Instant::now();
        let answer = tunnel.curl("http://localhost:18081/");
        println!("answered in {:?}", since.elapsed());
        assert_eq!(answer, ("hello".to_string(), String::new()));
        assert!(since.elapsed() < Duration::from_secs(8));
    });
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}

/// Отдача по узкому каналу не принимается за потерю связи.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_slow_upload_is_not_a_lost_connection() {
    const SIZE: usize = 3 * 1024 * 1024;
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let target = counting_service(&mut root);
    let wire = middleman(2224);
    let tunnel = Running::start_via(wire.port, TunnelKind::Local, free_port(), target);
    wire.set(NARROW);
    let mut client = tunnel.connect();
    client
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let mut sender = client.try_clone().unwrap();
    let upload = thread::spawn(move || {
        sender.write_all(&vec![7; SIZE])?;
        sender.shutdown(Shutdown::Write)
    });
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(45) {
        assert!(
            tunnel.is_running(),
            "after {:?}: {:?}",
            since.elapsed(),
            tunnel.state()
        );
        thread::sleep(Duration::from_millis(200));
    }
    wire.set(PASSES);
    upload.join().unwrap().unwrap();
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    assert_eq!(answer.trim(), format!("got {SIZE}"));
    sh(&mut root, "pkill -f '[n]c -lk' || true");
}
