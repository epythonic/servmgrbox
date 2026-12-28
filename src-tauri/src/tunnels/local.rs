//! Туннели, которые слушают на этом компьютере: пересылка к одной цели и
//! прокси SOCKS5.

use super::pump::pump;
use super::sessions::{Opened, Pool, Refused};
use super::socks::{
    refuse, socks_message, socks_target, SOCKS_CONNECTION_REFUSED, SOCKS_GENERAL_FAILURE,
    SOCKS_HANDSHAKE_TIMEOUT, SOCKS_SUCCEEDED,
};
use super::{connect, End, Listening, Reconnection, Shared, ACCEPT_PAUSE};
use crate::ssh::{ensure_login_secrets, Cancellation, SshClient};
use crate::storage::Store;
use crate::tunnel_failure::{TunnelFailure, TunnelReason};
use crate::tunnels::TunnelKind;
use std::io::{ErrorKind, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Как часто закрывать лишние сеансы.
const PRUNE_INTERVAL: Duration = Duration::from_secs(5);

/// Принимает соединение, если оно есть, и возвращает его в блокирующий режим:
/// на macOS оно наследует неблокирующий режим слушающего сокета, на Linux — нет.
pub(super) fn accept_client(listener: &TcpListener) -> std::io::Result<Option<TcpStream>> {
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

/// Адреса, на которых слушать. `localhost` значит оба: на macOS система первым
/// называет `::1`, и программа, которая идёт на `127.0.0.1`, получала бы отказ.
fn bind_addresses(host: &str, port: u16) -> Result<Vec<SocketAddr>, TunnelFailure> {
    let unknown = |detail: &str| TunnelFailure::at(TunnelReason::AddressUnknown, host, detail);
    if host.eq_ignore_ascii_case("localhost") {
        return Ok(vec![
            (Ipv4Addr::LOCALHOST, port).into(),
            (Ipv6Addr::LOCALHOST, port).into(),
        ]);
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let mut addresses: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|error| unknown(&error.to_string()))?
        .collect();
    addresses.sort();
    addresses.dedup();
    if addresses.is_empty() {
        return Err(unknown(""));
    }
    Ok(addresses)
}

/// Прокси работает без пароля, поэтому слушать может только этот компьютер:
/// иначе им пользовались бы другие. Для обычной пересылки такого запрета нет,
/// о нелокальном адресе интерфейс спрашивает при сохранении.
fn ensure_loopback(host: &str, addresses: &[SocketAddr]) -> Result<(), TunnelFailure> {
    if addresses.iter().all(|address| address.ip().is_loopback()) {
        Ok(())
    } else {
        Err(TunnelFailure::at(TunnelReason::NotLoopback, host, ""))
    }
}

/// Причина, по которой система не дала слушать адрес.
fn listen_failure(address: SocketAddr, error: &std::io::Error) -> TunnelFailure {
    let reason = match error.kind() {
        ErrorKind::AddrInUse => TunnelReason::PortBusy,
        ErrorKind::PermissionDenied => TunnelReason::PortForbidden,
        ErrorKind::AddrNotAvailable => TunnelReason::AddressUnknown,
        _ => TunnelReason::NotListening,
    };
    TunnelFailure::at(reason, address.to_string(), &error.to_string())
}

/// Занимает все адреса туннеля. Адрес, которого на компьютере нет, пропускается,
/// если есть другой: так бывает у `localhost` без IPv6. Занятый не пропускается:
/// часть программ попадала бы к чужой службе.
fn listen(addresses: &[SocketAddr]) -> Result<Vec<TcpListener>, TunnelFailure> {
    let mut listeners = Vec::new();
    let mut missing = None;
    for &address in addresses {
        let bound = TcpListener::bind(address).and_then(|listener| {
            listener.set_nonblocking(true)?;
            Ok(listener)
        });
        match bound {
            Ok(listener) => listeners.push(listener),
            Err(error) => {
                let failure = listen_failure(address, &error);
                if failure.reason != TunnelReason::AddressUnknown {
                    return Err(failure);
                }
                missing = Some(failure);
            }
        }
    }
    match missing {
        Some(failure) if listeners.is_empty() => Err(failure),
        _ => Ok(listeners),
    }
}

/// Закрывает пришедших, пока связи с сервером нет: отказ лучше ожидания.
fn turn_away(listeners: &[TcpListener]) {
    for listener in listeners {
        while matches!(accept_client(listener), Ok(Some(_))) {}
    }
}

/// Работает, пока туннель не остановят или он не остановится сам. Порт свободен,
/// когда функция вернулась.
pub(super) fn run(shared: &Arc<Shared>, store: &Store) -> Result<(), End> {
    let config = &shared.config;
    let addresses = bind_addresses(&config.bind_host, config.bind_port)?;
    if config.kind == TunnelKind::Socks {
        ensure_loopback(&config.bind_host, &addresses)?;
    }
    let listeners = listen(&addresses)?;
    let listens = listeners
        .iter()
        .filter_map(|listener| Some(listener.local_addr().ok()?.ip().to_string()))
        .collect::<Vec<_>>();
    let mut reconnection = Reconnection::default();
    let mut client = connect(shared, store, || {})?;
    while let Some(current) = client {
        let pool = Arc::new(Pool::new(current).map_err(End::question_or_failure)?);
        reconnection.connected();
        shared.running(Listening {
            addresses: Some(listens.clone()),
            narrowed: false,
        });
        let ended = serve(shared, store, &listeners, &pool);
        pool.close();
        let Some(failure) = ended? else {
            return Ok(());
        };
        client = reconnection.wait(shared, store, failure, || turn_away(&listeners))?;
    }
    Ok(())
}

/// Раздаёт соединения по сеансам. `None` — туннель остановили, иначе причина,
/// по которой связь потеряна.
fn serve(
    shared: &Arc<Shared>,
    store: &Store,
    listeners: &[TcpListener],
    pool: &Arc<Pool>,
) -> Result<Option<TunnelFailure>, End> {
    let mut next_prune = Instant::now() + PRUNE_INTERVAL;
    while shared.is_wanted() {
        if let Some(detail) = pool.lost() {
            return Ok(Some(TunnelFailure::at(TunnelReason::Lost, "", &detail)));
        }
        let mut idle = true;
        for listener in listeners {
            let accepted = accept_client(listener).map_err(|error| {
                TunnelFailure::at(TunnelReason::NotListening, "", &error.to_string())
            })?;
            if let Some(socket) = accepted {
                idle = false;
                let (shared, store, pool) = (shared.clone(), store.clone(), pool.clone());
                thread::spawn(move || {
                    let _open = shared.connection();
                    serve_client(&shared, &store, &pool, socket);
                });
            }
        }
        if Instant::now() >= next_prune {
            next_prune = Instant::now() + PRUNE_INTERVAL;
            pool.prune();
        }
        shared.refresh();
        if idle {
            thread::sleep(ACCEPT_PAUSE);
        }
    }
    Ok(None)
}

/// Обслуживает одного клиента до конца. Чужой протокол и клиент, который ушёл
/// сам, отказом туннеля не считаются.
fn serve_client(shared: &Shared, store: &Store, pool: &Arc<Pool>, mut socket: TcpStream) {
    let config = &shared.config;
    let is_socks = config.kind == TunnelKind::Socks;
    let (host, port) = if is_socks {
        match socks_target(&mut socket, SOCKS_HANDSHAKE_TIMEOUT) {
            Ok(target) => target,
            Err(_) => return,
        }
    } else {
        (config.target_host.clone(), config.target_port)
    };
    let (store, server_id) = (store.clone(), config.server_id.clone());
    let opened = pool.open(&host, port, move || {
        let profile = store.get_server(&server_id)?;
        // При запертом хранилище войти нечем: незачем и беспокоить сервер.
        ensure_login_secrets(&profile, &store)?;
        SshClient::connect_with_cancellation(&profile, &Cancellation::default(), &store)
    });
    match opened {
        Opened::Channel(channel, seat) => {
            if is_socks && socket.write_all(&socks_message(SOCKS_SUCCEEDED)).is_err() {
                // Канал уже открыт, и закрыть его надо по правилам.
                super::pump::abandon(channel, &seat.0.alive);
                return;
            }
            // Обрыв соединения — дело клиента и цели, туннель в порядке.
            let _ = pump(channel, socket, &seat.0);
        }
        Opened::Refused(Refused { reason, detail }) => {
            shared.refused(&host, port, reason, detail);
            if is_socks {
                refuse(&mut socket, &socks_message(SOCKS_CONNECTION_REFUSED));
            }
        }
        // Остановка и потеря связи — не отказ цели.
        Opened::Gone if is_socks => {
            refuse(&mut socket, &socks_message(SOCKS_GENERAL_FAILURE));
        }
        Opened::Gone => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Прокси слушает только этот компьютер, а `localhost` — оба его адреса.
    #[test]
    fn a_proxy_listens_to_this_computer_only() {
        let checked = |host: &str| {
            bind_addresses(host, 1080)
                .and_then(|found| ensure_loopback(host, &found).map(|()| found))
        };
        for local in ["127.0.0.1", "::1", "127.0.0.9"] {
            assert_eq!(checked(local).unwrap().len(), 1);
        }
        let both = checked("LocalHost").unwrap();
        assert_eq!(
            both.iter()
                .map(|address| address.ip().to_string())
                .collect::<Vec<_>>(),
            ["127.0.0.1", "::1"]
        );
        for open in ["0.0.0.0", "::", "192.168.1.10"] {
            assert_eq!(checked(open).unwrap_err().reason, TunnelReason::NotLoopback);
        }
        assert_eq!(
            checked("no.such.host.invalid").unwrap_err().reason,
            TunnelReason::AddressUnknown
        );
    }

    /// Чего система не дала, названо причиной, а занятый адрес не пропущен.
    #[test]
    fn a_port_that_cannot_be_listened_to_is_explained() {
        let busy = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = busy.local_addr().unwrap();
        let failure = listen(&[(Ipv6Addr::LOCALHOST, address.port()).into(), address]).unwrap_err();
        assert_eq!(failure.reason, TunnelReason::PortBusy);
        assert_eq!(failure.target, address.to_string());
        // Адрес для документации: у этого компьютера его нет.
        let elsewhere: SocketAddr = "192.0.2.1:0".parse().unwrap();
        assert_eq!(
            listen(&[elsewhere]).unwrap_err().reason,
            TunnelReason::AddressUnknown
        );
        assert_eq!(
            listen(&[elsewhere, "127.0.0.1:0".parse().unwrap()])
                .unwrap()
                .len(),
            1
        );
    }
}
