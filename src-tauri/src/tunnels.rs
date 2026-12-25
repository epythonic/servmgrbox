//! Туннели через SSH: локальная и обратная пересылка порта, прокси SOCKS5.
//!
//! У каждого запущенного туннеля свой поток, который только принимает
//! соединения. Каждое соединение обслуживает отдельный поток, поэтому
//! медленный клиент не задерживает остальных.

mod pump;
mod socks;

use self::pump::{pump, release, Flow, SSH_WOULD_BLOCK};
use self::socks::{
    refuse, socks_message, socks_target, SOCKS_CONNECTION_REFUSED, SOCKS_GENERAL_FAILURE,
    SOCKS_HANDSHAKE_TIMEOUT, SOCKS_SUCCEEDED,
};
use crate::models::{TunnelConfig, TunnelStatus};
use crate::ssh::{SshClient, KEEPALIVE_INTERVAL_SECONDS};
use crate::storage::Store;
use std::collections::HashMap;
use std::io::{ErrorKind, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};
use std::thread;
use std::time::{Duration, Instant};

/// Пауза между проверками, нет ли нового соединения.
const ACCEPT_PAUSE: Duration = Duration::from_millis(40);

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

#[cfg(test)]
mod live_tests;
