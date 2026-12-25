//! Туннели через настоящий sshd; серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::remote_write::live_tests::{firewall_server_turn, sh};
use crate::ssh::live_tests::Live;
use crate::sudo::live_tests::root_client;
use std::io::Read;
use std::net::Shutdown;
use std::process::Command;

/// Запущенный туннель; останавливается вместе со значением.
struct Running {
    config: TunnelConfig,
    _live: Live,
}

impl Running {
    /// Запускает туннель к `sbx-alpine-fw`. `target` — порт цели на
    /// `127.0.0.1` с той стороны, куда он ведёт.
    fn start(kind: &str, target: u16) -> Self {
        Self::start_on(kind, free_port(), target)
    }

    /// То же с заданным портом приёма.
    fn start_on(kind: &str, port: u16, target: u16) -> Self {
        Self::start_via(2224, kind, port, target)
    }

    /// То же через порт SSH на этом компьютере.
    fn start_via(ssh_port: u16, kind: &str, port: u16, target: u16) -> Self {
        let live = Live::new();
        let server = live.trusted_server(ssh_port);
        let config = TunnelConfig {
            id: uuid::Uuid::new_v4().to_string(),
            server_id: server.id,
            name: kind.to_string(),
            kind: kind.to_string(),
            bind_host: "127.0.0.1".to_string(),
            bind_port: port,
            target_host: "127.0.0.1".to_string(),
            target_port: target,
        };
        start(live.store.clone(), config.clone()).unwrap();
        Self {
            config,
            _live: live,
        }
    }

    /// Порт приёма.
    fn port(&self) -> u16 {
        self.config.bind_port
    }

    /// Текущее состояние.
    fn status(&self) -> TunnelStatus {
        statuses(std::slice::from_ref(&self.config.id)).remove(0)
    }

    /// Подключается к порту на этом компьютере, дождавшись его.
    fn connect(&self) -> TcpStream {
        for _ in 0..100 {
            if let Ok(stream) = TcpStream::connect(("127.0.0.1", self.port())) {
                stream
                    .set_read_timeout(Some(Duration::from_secs(8)))
                    .unwrap();
                return stream;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("the tunnel does not listen: {:?}", self.status().error);
    }

    /// Запрос через прокси. Возвращает ответ и ошибку `curl`.
    fn curl(&self, port: u16) -> (String, String) {
        drop(self.connect());
        let output = Command::new("curl")
            .args(["-sS", "-m", "8", "--socks5-hostname"])
            .arg(format!("127.0.0.1:{}", self.port()))
            .arg(format!("http://localhost:{port}/"))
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
fn freezable_link(frozen: Arc<AtomicBool>) -> u16 {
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
    let tunnel = Running::start("local", counting_service(&mut root));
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
    let tunnel = Running::start("socks", 0);
    let _silent = tunnel.connect();
    for _ in 0..3 {
        let started = Instant::now();
        assert_eq!(tunnel.curl(18081), ("hello".to_string(), String::new()));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
    let (_, error) = tunnel.curl(9);
    assert!(error.contains("(97)") && error.contains("(5)"), "{error}");
    assert_eq!(tunnel.curl(18081).0, "hello");
    assert!(tunnel.status().running);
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
    let tunnel = Running::start_on("remote", 18082, target_port);
    let listening = "netstat -tln | grep -c '127.0.0.1:18082 ' || true";
    let wait_for = |root: &mut SshClient, count: &str| {
        (0..50).any(|_| {
            thread::sleep(Duration::from_millis(100));
            sh(root, listening) == count
        })
    };
    assert!(wait_for(&mut root, "1"), "{:?}", tunnel.status().error);
    let answers = sh(
        &mut root,
        "for i in 1 2 3; do (echo $i | nc -w 5 127.0.0.1 18082 > /tmp/tunnel-$i) & done; wait; for i in 1 2 3; do cat /tmp/tunnel-$i; echo; rm /tmp/tunnel-$i; done",
    );
    assert_eq!(answers, "you said 1\nyou said 2\nyou said 3");

    // Второй туннель на тот же порт сервер не разрешает, и причина видна.
    let second = Running::start_on("remote", 18082, target_port);
    assert!((0..50).any(|_| {
        thread::sleep(Duration::from_millis(100));
        !second.status().running
    }));
    assert!(second.status().error.unwrap().contains("remote forwarding"));

    assert!(tunnel.status().running);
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
    let tunnel = Running::start_via(ssh_port, "remote", 18083, target_port);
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
    assert!(tunnel.status().running);
    target.join().unwrap();
}
