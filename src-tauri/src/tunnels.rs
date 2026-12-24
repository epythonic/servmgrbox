//! Туннели через SSH: локальная и обратная пересылка порта, прокси SOCKS5.
//!
//! У каждого запущенного туннеля свой поток, который только принимает
//! соединения. Каждое соединение обслуживает отдельный поток, поэтому
//! медленный клиент не задерживает остальных.

use crate::models::{TunnelConfig, TunnelStatus};
use crate::ssh::{SshClient, KEEPALIVE_INTERVAL_SECONDS};
use crate::storage::Store;
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};
use std::thread;
use std::time::{Duration, Instant};

/// Срок на всё рукопожатие SOCKS5.
const SOCKS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Пауза между проверками, нет ли нового соединения.
const ACCEPT_PAUSE: Duration = Duration::from_millis(40);
/// Сколько непереданных данных копить в одну сторону.
const BUFFER_LIMIT: usize = 256 * 1024;
/// Сколько ждать, пока клиент SOCKS5 прочитает отказ и закроет соединение.
const SOCKS_REFUSAL_TIMEOUT: Duration = Duration::from_secs(1);
/// Код libssh2 «операция ещё не завершена» в неблокирующем режиме.
const SSH_WOULD_BLOCK: ssh2::ErrorCode = ssh2::ErrorCode::Session(-37);
/// Ответы SOCKS5 (RFC 1928, раздел 6).
const SOCKS_SUCCEEDED: u8 = 0;
const SOCKS_GENERAL_FAILURE: u8 = 1;
const SOCKS_CONNECTION_REFUSED: u8 = 5;
const SOCKS_UNKNOWN_COMMAND: u8 = 7;
const SOCKS_UNKNOWN_ADDRESS_TYPE: u8 = 8;

/// Состояние запущенного или остановившегося туннеля.
struct Runtime {
    /// Снимается, чтобы остановить туннель, и самим туннелем при сбое.
    running: Arc<AtomicBool>,
    /// Почему туннель остановился сам.
    error: Arc<Mutex<Option<String>>>,
}

/// Туннели, которые запускались с начала работы приложения, по идентификатору.
static RUNTIMES: OnceLock<Mutex<HashMap<String, Runtime>>> = OnceLock::new();

/// Общий список туннелей.
fn runtimes() -> &'static Mutex<HashMap<String, Runtime>> {
    RUNTIMES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Запускает туннель в отдельном потоке; прежний с тем же идентификатором
/// останавливается. Сбой запуска виден потом в `statuses`.
pub fn start(store: Store, tunnel: TunnelConfig) -> Result<TunnelStatus, String> {
    stop(&tunnel.id)?;
    let running = Arc::new(AtomicBool::new(true));
    let error = Arc::new(Mutex::new(None));
    runtimes()
        .lock()
        .map_err(|_| "Tunnel state lock was poisoned".to_string())?
        .insert(
            tunnel.id.clone(),
            Runtime {
                running: running.clone(),
                error: error.clone(),
            },
        );
    let id = tunnel.id.clone();
    thread::spawn(move || {
        let result = if tunnel.kind == "remote" {
            run_remote(&store, &tunnel, &running)
        } else {
            run_local(&store, &tunnel, &running)
        };
        if let Err(message) = result {
            if let Ok(mut current) = error.lock() {
                // Состояние туннеля хранит причину текстом, без пометок.
                *current = Some(crate::ssh::error_text(&message));
            }
        }
        running.store(false, Ordering::SeqCst);
    });
    Ok(TunnelStatus {
        id,
        running: true,
        error: None,
    })
}

/// Просит туннель остановиться. Его соединения закрываются вместе с ним.
pub fn stop(id: &str) -> Result<(), String> {
    if let Some(runtime) = runtimes()
        .lock()
        .map_err(|_| "Tunnel state lock was poisoned".to_string())?
        .get(id)
    {
        runtime.running.store(false, Ordering::SeqCst);
    }
    Ok(())
}

/// Просит остановиться все туннели.
pub fn stop_all() {
    if let Ok(states) = runtimes().lock() {
        for runtime in states.values() {
            runtime.running.store(false, Ordering::SeqCst);
        }
    }
}

/// Состояния туннелей в порядке `ids`. Не запускавшийся туннель остановлен.
pub fn statuses(ids: &[String]) -> Vec<TunnelStatus> {
    let Ok(states) = runtimes().lock() else {
        return vec![];
    };
    ids.iter()
        .map(|id| {
            states
                .get(id)
                .map(|runtime| TunnelStatus {
                    id: id.clone(),
                    running: runtime.running.load(Ordering::SeqCst),
                    error: runtime.error.lock().ok().and_then(|value| value.clone()),
                })
                .unwrap_or(TunnelStatus {
                    id: id.clone(),
                    running: false,
                    error: None,
                })
        })
        .collect()
}

/// Принимает соединение, если оно есть, и возвращает его в блокирующий режим:
/// на macOS оно наследует неблокирующий режим слушающего сокета, на Linux — нет.
fn accept_client(listener: &TcpListener) -> std::io::Result<Option<TcpStream>> {
    match listener.accept() {
        Ok((socket, _)) => {
            // Клиент мог уже отключиться: это не повод останавливать туннель.
            Ok(socket.set_nonblocking(false).is_ok().then_some(socket))
        }
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::WouldBlock | ErrorKind::ConnectionAborted | ErrorKind::Interrupted
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Слушает порт на этом компьютере: пересылка к одной цели или SOCKS5.
fn run_local(
    store: &Store,
    tunnel: &TunnelConfig,
    running: &Arc<AtomicBool>,
) -> Result<(), String> {
    let listener = if tunnel.kind == "socks" {
        let addresses = loopback_bind_addresses(&tunnel.bind_host, tunnel.bind_port)?;
        TcpListener::bind(addresses.as_slice())
    } else {
        TcpListener::bind((tunnel.bind_host.as_str(), tunnel.bind_port))
    }
    .map_err(|error| {
        format!(
            "Could not bind {}:{}: {error}",
            tunnel.bind_host, tunnel.bind_port
        )
    })?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("Could not configure tunnel listener: {error}"))?;
    while running.load(Ordering::SeqCst) {
        let Some(socket) =
            accept_client(&listener).map_err(|error| format!("Tunnel listener failed: {error}"))?
        else {
            thread::sleep(ACCEPT_PAUSE);
            continue;
        };
        let store = store.clone();
        let tunnel = tunnel.clone();
        let running = running.clone();
        thread::spawn(move || {
            if let Err(error) = serve_local(&store, &tunnel, socket, &running) {
                eprintln!("servmgrbox tunnel connection failed: {error}");
            }
        });
    }
    Ok(())
}

/// Обслуживает одного клиента локального туннеля или SOCKS5 до конца.
fn serve_local(
    store: &Store,
    tunnel: &TunnelConfig,
    mut socket: TcpStream,
    running: &AtomicBool,
) -> Result<(), String> {
    let is_socks = tunnel.kind == "socks";
    let (host, port) = if is_socks {
        socks_target(&mut socket, SOCKS_HANDSHAKE_TIMEOUT)?
    } else {
        (tunnel.target_host.clone(), tunnel.target_port)
    };
    let mut fail = |code: u8, error: String| {
        if is_socks {
            refuse(&mut socket, &socks_message(code));
        }
        error
    };
    // Пока клиент присылал запрос, туннель могли остановить.
    if !running.load(Ordering::SeqCst) {
        return Ok(());
    }
    let mut client = store
        .get_server(&tunnel.server_id)
        .and_then(|profile| SshClient::connect_with_cancellation(&profile, None, store))
        .map_err(|error| fail(SOCKS_GENERAL_FAILURE, error))?;
    if !running.load(Ordering::SeqCst) {
        return Ok(());
    }
    let channel = client
        .direct_tcpip(&host, port)
        .map_err(|error| fail(SOCKS_CONNECTION_REFUSED, error))?;
    if is_socks {
        socket
            .write_all(&socks_message(SOCKS_SUCCEEDED))
            .map_err(|error| error.to_string())?;
    }
    client.set_nonblocking()?;
    pump(channel, socket, running, &AtomicBool::new(false))
}

/// Просит сервер слушать порт и передаёт соединения с него цели, доступной с
/// этого компьютера.
fn run_remote(
    store: &Store,
    tunnel: &TunnelConfig,
    running: &Arc<AtomicBool>,
) -> Result<(), String> {
    let profile = store.get_server(&tunnel.server_id)?;
    let mut client = SshClient::connect_with_cancellation(&profile, None, store)?;
    // Запрос ждёт ответа сервера, поэтому сессия становится неблокирующей
    // только после него. Дальше на ней сидят и приём, и все каналы.
    let (mut listener, _) = client
        .session_mut()
        .channel_forward_listen(tunnel.bind_port, Some(&tunnel.bind_host), None)
        .map_err(|error| format!("Could not request remote forwarding: {error}"))?;
    client.set_nonblocking()?;
    let keepalive_interval = Duration::from_secs(KEEPALIVE_INTERVAL_SECONDS.into());
    let mut next_keepalive = Instant::now() + keepalive_interval;
    let sent = Arc::new(AtomicBool::new(false));
    while running.load(Ordering::SeqCst) {
        if Instant::now() >= next_keepalive {
            next_keepalive = Instant::now() + keepalive_interval;
            // Без этого обрыв простаивающего туннеля никто не заметит. Если
            // каналы недавно отправляли данные, проверка не нужна и опасна:
            // при полном буфере libssh2 начала бы пакет и бросила его, а он
            // задержал бы все каналы.
            if !sent.swap(false, Ordering::SeqCst) {
                match client.session_mut().keepalive_send() {
                    Err(error) if error.code() != SSH_WOULD_BLOCK => {
                        return Err(format!("The connection to the server was lost: {error}"));
                    }
                    _ => {}
                }
            }
        }
        match listener.accept() {
            Ok(mut channel) => {
                let target_host = tunnel.target_host.clone();
                let target_port = tunnel.target_port;
                let running = running.clone();
                let sent = sent.clone();
                thread::spawn(move || {
                    let result = match TcpStream::connect((target_host.as_str(), target_port)) {
                        Ok(socket) => pump(channel, socket, &running, &sent),
                        Err(error) => {
                            release(&mut channel, &mut Flow::default(), &running);
                            Err(format!("Could not reach local tunnel target: {error}"))
                        }
                    };
                    if let Err(error) = result {
                        eprintln!("servmgrbox remote tunnel connection failed: {error}");
                    }
                });
            }
            Err(error) if error.code() == SSH_WOULD_BLOCK => thread::sleep(ACCEPT_PAUSE),
            Err(error) => return Err(format!("Remote tunnel failed: {error}")),
        }
    }
    Ok(())
}

/// Одно направление передачи.
#[derive(Default)]
struct Flow {
    /// Прочитано, но ещё не отдано.
    buffer: Vec<u8>,
    /// Последняя отправка не прошла: получатель пока не готов.
    blocked: bool,
    /// Источник закончил отправку.
    source_done: bool,
    /// Получателю передано всё, включая конец данных.
    finished: bool,
}

impl Flow {
    /// Можно ли читать ещё.
    fn wants_more(&self) -> bool {
        !self.source_done && self.buffer.len() < BUFFER_LIMIT
    }

    /// Всё отдано, осталось сообщить получателю о конце.
    fn is_drained(&self) -> bool {
        self.source_done && self.buffer.is_empty() && !self.finished
    }

    /// Отдаёт накопленное; сообщает, сдвинулось ли дело.
    fn drain_into(&mut self, target: &mut impl Write) -> std::io::Result<bool> {
        if self.buffer.is_empty() {
            return Ok(false);
        }
        match target.write(&self.buffer) {
            Ok(0) => Err(ErrorKind::WriteZero.into()),
            Ok(size) => {
                self.buffer.drain(..size);
                self.blocked = false;
                Ok(true)
            }
            Err(error) if is_not_ready(&error) => {
                self.blocked = true;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}

/// Операция не удалась только потому, что данных или места пока нет.
fn is_not_ready(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

/// Передаёт данные между каналом SSH и сокетом, пока обе стороны не закончат,
/// сервер не закроет канал или туннель не остановят. Сессия канала уже
/// неблокирующая. `sent` поднимается, когда в канал ушли данные.
///
/// Направления независимы: клиент, закончивший отправку, всё равно получает
/// ответ целиком.
fn pump(
    mut channel: ssh2::Channel,
    mut socket: TcpStream,
    running: &AtomicBool,
    sent: &AtomicBool,
) -> Result<(), String> {
    socket
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let mut to_ssh = Flow::default();
    let result = exchange(&mut channel, &mut socket, &mut to_ssh, running, sent);
    // Клиент не должен ждать, пока закроется канал.
    drop(socket);
    release(&mut channel, &mut to_ssh, running);
    result
}

/// Закрывает канал и ждёт подтверждения сервера, пока туннель работает.
///
/// В обратном туннеле все каналы делят одну сессию. Пакет, отправленный не
/// целиком, libssh2 хранит до повтора той же операции, а остальным каналам до
/// этого отказывает, поэтому бросить канал на полпути нельзя: туннель встал бы
/// целиком. Канал без подтверждения остался бы в памяти до конца сессии.
fn release(channel: &mut ssh2::Channel, to_ssh: &mut Flow, running: &AtomicBool) {
    let mut scratch = [0u8; 32 * 1024];
    while running.load(Ordering::SeqCst) {
        // Чтение тоже отправляет пакеты, и начатый надо закончить. Сами данные
        // уже никому не нужны.
        let _ = channel.read(&mut scratch);
        // При нулевом окне пакет не мог быть начат, а ждать окна можно вечно.
        let unfinished = to_ssh.blocked && channel.write_window().remaining > 0;
        if !unfinished || !matches!(to_ssh.drain_into(channel), Ok(false)) {
            to_ssh.blocked = false;
            match channel.close() {
                Err(error) if error.code() == SSH_WOULD_BLOCK => {}
                _ => return,
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Цикл передачи для `pump`.
fn exchange(
    channel: &mut ssh2::Channel,
    socket: &mut TcpStream,
    to_ssh: &mut Flow,
    running: &AtomicBool,
    sent: &AtomicBool,
) -> Result<(), String> {
    let mut chunk = [0u8; 32 * 1024];
    let mut to_socket = Flow::default();
    while running.load(Ordering::SeqCst) && !(to_ssh.finished && to_socket.finished) {
        let mut progressed = false;
        if to_ssh.wants_more() {
            match socket.read(&mut chunk) {
                Ok(size) => {
                    to_ssh.source_done = size == 0;
                    to_ssh.buffer.extend_from_slice(&chunk[..size]);
                    progressed = true;
                }
                Err(error) if is_not_ready(&error) => {}
                Err(error) => return Err(format!("Tunnel socket read failed: {error}")),
            }
        }
        if to_ssh
            .drain_into(channel)
            .map_err(|error| format!("Tunnel SSH write failed: {error}"))?
        {
            sent.store(true, Ordering::SeqCst);
            progressed = true;
        }
        if to_ssh.is_drained() {
            match channel.send_eof() {
                Ok(()) => to_ssh.finished = true,
                Err(error) if error.code() == SSH_WOULD_BLOCK => {}
                Err(error) => return Err(format!("Tunnel SSH write failed: {error}")),
            }
        }
        if to_socket.wants_more() {
            match channel.read(&mut chunk) {
                // Ноль байт бывает и без конца данных, поэтому решает `eof`.
                Ok(0) => to_socket.source_done = channel.eof(),
                Ok(size) => {
                    to_socket.buffer.extend_from_slice(&chunk[..size]);
                    progressed = true;
                }
                Err(error) if is_not_ready(&error) => {}
                Err(error) => return Err(format!("Tunnel SSH read failed: {error}")),
            }
        }
        progressed |= to_socket
            .drain_into(socket)
            .map_err(|error| format!("Tunnel socket write failed: {error}"))?;
        if to_socket.is_drained() {
            // Клиент мог уже закрыть соединение: сообщать тогда некому.
            let _ = socket.shutdown(Shutdown::Write);
            to_socket.finished = true;
        }
        // Сервер закрыл канал целиком: клиента, который ещё не закончил,
        // никто не слушает.
        if to_socket.finished && channel.wait_close().is_ok() {
            break;
        }
        if !progressed {
            thread::sleep(Duration::from_millis(4));
        }
    }
    Ok(())
}

/// Адреса для прокси SOCKS5. Он работает без аутентификации, поэтому слушать
/// может только локальный адрес: иначе им пользовались бы другие компьютеры.
/// Для обычной пересылки такого запрета нет, о нелокальном адресе интерфейс
/// спрашивает при сохранении.
fn loopback_bind_addresses(bind_host: &str, bind_port: u16) -> Result<Vec<SocketAddr>, String> {
    let addresses = match bind_host.parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, bind_port)],
        Err(_) => (bind_host, bind_port)
            .to_socket_addrs()
            .map_err(|error| format!("Could not resolve tunnel bind host {bind_host}: {error}"))?
            .collect::<Vec<_>>(),
    };
    if addresses.is_empty() {
        return Err(format!(
            "Tunnel bind host {bind_host} did not resolve to an address"
        ));
    }
    if addresses.iter().any(|address| !address.ip().is_loopback()) {
        return Err(format!(
            "SOCKS5 proxies must bind to a loopback address (127.0.0.1 or ::1). Binding {bind_host} would expose an unauthenticated proxy to other machines."
        ));
    }
    Ok(addresses)
}

/// Чтение с общим сроком: клиент, присылающий по байту, не продлевает его.
struct Deadline<'a> {
    stream: &'a mut TcpStream,
    until: Instant,
}

impl Deadline<'_> {
    /// Читает ровно `N` байт.
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut bytes = [0; N];
        self.fill(&mut bytes)?;
        Ok(bytes)
    }

    /// Читает столько байт, сколько указано в первом из них.
    fn counted(&mut self) -> Result<Vec<u8>, String> {
        let [length] = self.bytes()?;
        let mut bytes = vec![0; length.into()];
        self.fill(&mut bytes)?;
        Ok(bytes)
    }

    /// Заполняет буфер или сообщает об истёкшем сроке.
    fn fill(&mut self, mut buffer: &mut [u8]) -> Result<(), String> {
        while !buffer.is_empty() {
            let left = self.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("The SOCKS client did not finish its request in time".to_string());
            }
            self.stream
                .set_read_timeout(Some(left))
                .map_err(|error| error.to_string())?;
            match self.stream.read(buffer) {
                Ok(0) => return Err("The SOCKS client disconnected".to_string()),
                Ok(size) => buffer = &mut buffer[size..],
                // Истёкший срок чтения проверит следующий проход.
                Err(error) if is_not_ready(&error) || error.kind() == ErrorKind::TimedOut => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(())
    }
}

/// Ответ на запрос SOCKS5. Адрес в нём нулевой: клиенту он не нужен.
fn socks_message(code: u8) -> [u8; 10] {
    [5, code, 0, 1, 0, 0, 0, 0, 0, 0]
}

/// Отправляет отказ и ждёт, пока клиент закроет соединение. Если закрыть его
/// с непрочитанным остатком запроса, клиент получит сброс вместо ответа.
fn refuse(stream: &mut TcpStream, message: &[u8]) {
    if stream.write_all(message).is_err() || stream.shutdown(Shutdown::Write).is_err() {
        return;
    }
    let mut rest = Deadline {
        stream,
        until: Instant::now() + SOCKS_REFUSAL_TIMEOUT,
    };
    while rest.bytes::<1>().is_ok() {}
}

/// Проводит рукопожатие SOCKS5 и возвращает цель. Имя хоста не разрешается:
/// это сделает сервер. Об отказе по содержанию запроса клиент получает ответ.
fn socks_target(stream: &mut TcpStream, timeout: Duration) -> Result<(String, u16), String> {
    let mut input = Deadline {
        stream,
        until: Instant::now() + timeout,
    };
    if input.bytes()? != [5] {
        return Err("Only SOCKS5 is supported".to_string());
    }
    if !input.counted()?.contains(&0) {
        refuse(input.stream, &[5, 0xff]);
        return Err("SOCKS client requires authentication".to_string());
    }
    input
        .stream
        .write_all(&[5, 0])
        .map_err(|error| error.to_string())?;
    let [_, command, _, address_type] = input.bytes()?;
    if command != 1 {
        refuse(input.stream, &socks_message(SOCKS_UNKNOWN_COMMAND));
        return Err("Only SOCKS CONNECT is supported".to_string());
    }
    let host = match address_type {
        1 => Ipv4Addr::from(input.bytes::<4>()?).to_string(),
        3 => String::from_utf8(input.counted()?)
            .ok()
            .filter(|host| !host.is_empty())
            .ok_or_else(|| {
                refuse(input.stream, &socks_message(SOCKS_GENERAL_FAILURE));
                "Invalid SOCKS host".to_string()
            })?,
        4 => Ipv6Addr::from(input.bytes::<16>()?).to_string(),
        _ => {
            refuse(input.stream, &socks_message(SOCKS_UNKNOWN_ADDRESS_TYPE));
            return Err("Invalid SOCKS address".to_string());
        }
    };
    Ok((host, u16::from_be_bytes(input.bytes()?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Клиент и принятое туннелем соединение с ним. Слушающий сокет
    /// неблокирующий, как в `run_local`.
    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        assert!(accept_client(&listener).unwrap().is_none());
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let accepted = loop {
            if let Some(socket) = accept_client(&listener).unwrap() {
                break socket;
            }
            thread::sleep(Duration::from_millis(5));
        };
        (client, accepted)
    }

    /// Проводит рукопожатие с клиентом, который присылает `parts` с паузами.
    /// Возвращает цель и всё, что получил клиент.
    fn handshake(parts: &'static [&'static [u8]]) -> (Result<(String, u16), String>, Vec<u8>) {
        let (mut client, mut accepted) = pair();
        let server = thread::spawn(move || socks_target(&mut accepted, Duration::from_secs(5)));
        for part in parts {
            // Паузы заставляют читать то, чего ещё нет: на macOS соединение без
            // возврата в блокирующий режим здесь обрывалось.
            thread::sleep(Duration::from_millis(30));
            client.write_all(part).unwrap();
        }
        let mut received = Vec::new();
        // Сброс соединения вместо ответа — ошибка туннеля.
        client.read_to_end(&mut received).unwrap();
        drop(client);
        (server.join().unwrap(), received)
    }

    /// Адреса всех видов читаются, даже если приходят по частям.
    #[test]
    fn socks_targets_of_every_kind_are_read() {
        let target = |host: &str, port| Ok((host.to_string(), port));
        let (result, received) = handshake(&[
            b"\x05",
            b"\x01\x00",
            b"\x05\x01\x00\x01\x0a\x00",
            b"\x00\x05\x00\x50",
        ]);
        assert_eq!((result, received), (target("10.0.0.5", 80), vec![5, 0]));
        let (result, _) = handshake(&[b"\x05\x02\x02\x00\x05\x01\x00\x03\x03web\x1f\x90"]);
        assert_eq!(result, target("web", 8080));
        let (result, _) = handshake(&[
            b"\x05\x01\x00\x05\x01\x00\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            b"\x01\x00\x16",
        ]);
        assert_eq!(result, target("::1", 22));
    }

    /// Отказ называет причину кодом SOCKS5; чужой протокол просто закрывается.
    #[test]
    fn unsupported_socks_requests_are_refused() {
        let refused = |code| vec![5, 0, 5, code, 0, 1, 0, 0, 0, 0, 0, 0];
        let cases: [(&'static [&'static [u8]], Vec<u8>); 5] = [
            (&[b"G"], vec![]),
            (&[b"\x05\x01\x02"], vec![5, 0xff]),
            (
                &[b"\x05\x01\x00\x05\x03\x00\x01\x0a\x00\x00\x05\x00\x50"],
                refused(SOCKS_UNKNOWN_COMMAND),
            ),
            (
                &[b"\x05\x01\x00\x05\x01\x00\x09\x01\x02"],
                refused(SOCKS_UNKNOWN_ADDRESS_TYPE),
            ),
            (
                &[b"\x05\x01\x00\x05\x01\x00\x03\x00\x00\x50"],
                refused(SOCKS_GENERAL_FAILURE),
            ),
        ];
        for (request, reply) in cases {
            let (result, received) = handshake(request);
            assert!(result.is_err(), "{request:?}");
            assert_eq!(received, reply, "{request:?}");
        }
    }

    /// Срок общий: клиент, присылающий по байту, его не продлевает.
    #[test]
    fn a_slow_socks_client_runs_out_of_time() {
        let (mut client, mut accepted) = pair();
        let started = Instant::now();
        let server = thread::spawn(move || socks_target(&mut accepted, Duration::from_millis(300)));
        for byte in b"\x05\x20" {
            client.write_all(&[*byte]).unwrap();
        }
        while !server.is_finished() && started.elapsed() < Duration::from_secs(5) {
            let _ = client.write_all(&[0]);
            thread::sleep(Duration::from_millis(40));
        }
        assert!(server.join().unwrap().unwrap_err().contains("in time"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// SOCKS5 слушает только локальные адреса.
    #[test]
    fn socks_is_bound_to_loopback_only() {
        assert!(loopback_bind_addresses("127.0.0.1", 1080).is_ok());
        assert!(loopback_bind_addresses("::1", 1080).is_ok());
        assert!(loopback_bind_addresses("0.0.0.0", 1080).is_err());
        assert!(loopback_bind_addresses("192.0.2.1", 1080).is_err());
    }
}

/// Туннели через настоящий sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::ssh::live_tests::Live;
    use crate::sudo::live_tests::root_client;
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
}
