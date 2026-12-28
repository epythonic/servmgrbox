//! Обратный туннель: слушает сервер, а цель видна с этого компьютера.

use super::pump::{abandon, pump};
use super::sessions::{Link, Seat};
use super::{connect, End, Listening, Reconnection, Shared, ACCEPT_PAUSE};
use crate::kernel_address::kernel_address;
use crate::script_output::{new_mark, sections};
use crate::ssh::exchange::SSH_WOULD_BLOCK;
use crate::ssh::Limits;
use crate::ssh::SshClient;
use crate::storage::Store;
use crate::tunnel_failure::{TunnelFailure, TunnelReason};
use crate::tunnels::TunnelRefusalReason;
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Скрипт, который называет адреса порта; его же проверяют сценарии в
/// `scripts/access/`.
const LISTENS_SCRIPT: &str = include_str!("../scripts/tunnel_listens.sh");
/// Предел его вывода.
const LISTENS_LIMIT: usize = 64 * 1024;
/// Сколько ждать, пока сервер отдаст порт прежнего запуска.
const PORT_PATIENCE: Duration = Duration::from_secs(1);
/// Сколько ждать соединения с целью на этом компьютере.
const TARGET_TIMEOUT: Duration = Duration::from_secs(10);
/// Сколько ждать сервер, прощаясь с ним.
const FAREWELL: Duration = Duration::from_secs(2);

/// Чей адрес: только сам сервер или кто угодно.
fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Сокеты порта из ответа `tunnel_listens.sh`: номер и адрес.
fn listening(output: &str, mark: &str) -> Vec<(String, IpAddr)> {
    let parts = sections(output, mark);
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let big_endian = lines("order") == ["big"];
    lines("listening")
        .iter()
        .filter_map(|line| {
            let (hex, socket) = line.split_once(' ')?;
            Some((socket.to_string(), kernel_address(hex, big_endian)?))
        })
        .collect()
}

/// Кто на сервере слушает этот порт; `None`, если узнать не удалось.
fn read_listening(client: &mut SshClient, port: u16) -> Option<Vec<(String, IpAddr)>> {
    let mark = new_mark();
    let output = client
        .read_script(
            LISTENS_SCRIPT,
            &[&mark, &port.to_string()],
            Limits::of_output(LISTENS_LIMIT),
        )
        .ok()?;
    Some(listening(&output, &mark))
}

/// Совпало ли настоящее место приёма с запрошенным. Адреса `sshd` выбирает по
/// своей настройке `GatewayPorts` и об этом не говорит. Уже — не беда, об этом
/// скажет экран. Шире — отказ: согласия открывать порт другим не было.
fn placed(asked: &str, found: Option<Vec<IpAddr>>) -> Result<Listening, TunnelFailure> {
    let Some(mut found) = found.filter(|found| !found.is_empty()) else {
        return Ok(Listening {
            addresses: None,
            narrowed: false,
        });
    };
    found.sort();
    found.dedup();
    let only_server = found.iter().all(IpAddr::is_loopback);
    let every_address = found.iter().any(IpAddr::is_unspecified);
    let addresses: Vec<String> = found.iter().map(ToString::to_string).collect();
    let asked_for_every = asked.parse::<IpAddr>().is_ok_and(|ip| ip.is_unspecified());
    // Просили адрес внутренней сети, а порт открылся бы и наружу.
    if (is_loopback(asked) && !only_server) || (every_address && !asked_for_every) {
        return Err(TunnelFailure::at(
            TunnelReason::WiderThanAsked,
            addresses.join(", "),
            "",
        ));
    }
    Ok(Listening {
        addresses: Some(addresses),
        narrowed: !is_loopback(asked) && only_server,
    })
}

/// Адреса, которые появились между двумя чтениями. Тот же порт на другом адресе
/// может слушать чужая служба, поэтому без первого чтения ответа нет: чужой
/// адрес сошёл бы за свой.
fn appeared(
    before: Option<Vec<(String, IpAddr)>>,
    after: Option<Vec<(String, IpAddr)>>,
) -> Option<Vec<IpAddr>> {
    let before = before?;
    let mut after = after?;
    after.retain(|socket| !before.contains(socket));
    Some(after.into_iter().map(|(_, address)| address).collect())
}

/// Просит сервер слушать порт. Порт прежнего запуска сервер отдаёт не сразу,
/// поэтому отказ повторяется недолго.
fn request(client: &mut SshClient, host: &str, port: u16) -> Result<ssh2::Listener, TunnelFailure> {
    let until = Instant::now() + PORT_PATIENCE;
    loop {
        match client
            .session_mut()
            .channel_forward_listen(port, Some(host), None)
        {
            Ok((listener, _)) => return Ok(listener),
            Err(_) if Instant::now() < until => thread::sleep(Duration::from_millis(200)),
            Err(_) => {
                return Err(TunnelFailure::at(
                    TunnelReason::RemoteRefused,
                    super::endpoint(host, port),
                    "",
                ))
            }
        }
    }
}

/// Чем закончилась работа на одном сеансе.
enum Ended {
    /// Туннель остановили.
    Stopped,
    /// Связь потеряна или порт пока не дали: можно пробовать снова.
    Lost(TunnelFailure),
}

/// Работает, пока туннель не остановят или он не остановится сам.
pub(super) fn run(shared: &Arc<Shared>, store: &Store) -> Result<(), End> {
    let mut reconnection = Reconnection::default();
    let mut client = connect(shared, store, || {})?;
    let mut has_worked = false;
    while let Some(current) = client {
        let ended = serve(shared, current, &mut reconnection, &mut has_worked)?;
        client = match ended {
            Ended::Stopped => return Ok(()),
            Ended::Lost(failure) => reconnection.wait(shared, store, failure, || {})?,
        };
    }
    Ok(())
}

/// Слушает на сервере по одному сеансу. `has_worked` поднимается, когда туннель
/// заработал: до того отказ сервера окончательный, после — повод попробовать ещё.
fn serve(
    shared: &Arc<Shared>,
    mut client: SshClient,
    reconnection: &mut Reconnection,
    has_worked: &mut bool,
) -> Result<Ended, End> {
    let config = &shared.config;
    // Запросы ниже ждут ответа сервера, поэтому сессия становится неблокирующей
    // только после них. Дальше на ней сидят и приём, и все каналы.
    let before = read_listening(&mut client, config.bind_port);
    let mut listener = match request(&mut client, &config.bind_host, config.bind_port) {
        Ok(listener) => listener,
        Err(failure) if *has_worked => return Ok(Ended::Lost(failure)),
        Err(failure) => return Err(failure.into()),
    };
    let found = appeared(before, read_listening(&mut client, config.bind_port));
    let listening = placed(&config.bind_host, found)?;
    let session = client.session_mut().clone();
    let link = Link::new(client).map_err(End::question_or_failure)?;
    *has_worked = true;
    reconnection.connected();
    shared.running(listening);
    while shared.is_wanted() && link.is_alive() {
        match listener.accept() {
            Ok(channel) => {
                let (shared, seat) = (shared.clone(), Seat::take(&link));
                thread::spawn(move || {
                    let _open = shared.connection();
                    serve_channel(&shared, channel, &seat);
                });
            }
            Err(error) if error.code() == SSH_WOULD_BLOCK => {
                shared.refresh();
                thread::sleep(ACCEPT_PAUSE);
            }
            Err(error) => link.lose(error.message()),
        }
    }
    let lost = link.lost();
    link.close();
    link.settle(FAREWELL);
    if let Some(detail) = lost {
        return Ok(Ended::Lost(TunnelFailure::at(
            TunnelReason::Lost,
            "",
            &detail,
        )));
    }
    // Туннель остановлен: сервер должен отдать порт до того, как об этом
    // скажет экран.
    session.set_blocking(true);
    session.set_timeout(FAREWELL.as_millis() as u32);
    drop(listener);
    let _ = session.disconnect(None, "The tunnel was stopped", None);
    Ok(Ended::Stopped)
}

/// Соединяется с целью на этом компьютере. Имя может значить несколько
/// адресов, и служба слушает не обязательно первый.
fn reach(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut failure = std::io::Error::from(std::io::ErrorKind::AddrNotAvailable);
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, TARGET_TIMEOUT) {
            Ok(socket) => return Ok(socket),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

/// Обслуживает одно соединение с сервера до конца.
fn serve_channel(shared: &Shared, channel: ssh2::Channel, seat: &Seat) {
    let config = &shared.config;
    match reach(&config.target_host, config.target_port) {
        Ok(socket) => {
            // Обрыв соединения — дело клиента и цели, туннель в порядке.
            let _ = pump(channel, socket, &seat.0);
        }
        Err(error) => {
            shared.refused(
                &config.target_host,
                config.target_port,
                TunnelRefusalReason::Local,
                error.to_string(),
            );
            abandon(channel, &seat.0.alive);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Адреса из ответа сервера читаются, испорченная строка пропущена.
    #[test]
    fn addresses_of_a_port_are_read() {
        let output = "M order\nlittle\nM listening\n0100007F 11\n00000000000000000000000001000000 12\nodd 13\n14\n";
        let found = listening(output, "M");
        assert_eq!(
            found,
            [
                ("11".to_string(), "127.0.0.1".parse().unwrap()),
                ("12".to_string(), "::1".parse().unwrap())
            ]
        );
    }

    /// Уже запрошенного — пометка, шире — отказ, неизвестно — так и сказано.
    #[test]
    fn the_real_place_is_compared_with_the_asked_one() {
        let at = |addresses: &[&str]| {
            Some(
                addresses
                    .iter()
                    .map(|address| address.parse().unwrap())
                    .collect::<Vec<IpAddr>>(),
            )
        };
        let own = at(&["::1", "127.0.0.1"]);
        for asked in ["localhost", "127.0.0.1", "::1"] {
            assert!(!placed(asked, own.clone()).unwrap().narrowed, "{asked}");
        }
        for asked in ["0.0.0.0", "::", "192.0.2.1", "server.example"] {
            let found = placed(asked, own.clone()).unwrap();
            assert!(found.narrowed, "{asked}");
            assert_eq!(found.addresses.unwrap(), ["127.0.0.1", "::1"]);
        }
        let open = placed("0.0.0.0", at(&["0.0.0.0", "::"])).unwrap();
        assert!(!open.narrowed);
        let failure = placed("127.0.0.1", at(&["0.0.0.0", "::"])).unwrap_err();
        assert_eq!(failure.reason, TunnelReason::WiderThanAsked);
        // Просили внутреннюю сеть, а не весь мир.
        for asked in ["10.8.0.1", "server.example"] {
            let failure = placed(asked, at(&["0.0.0.0"])).unwrap_err();
            assert_eq!(failure.reason, TunnelReason::WiderThanAsked, "{asked}");
            assert!(!placed(asked, at(&["10.8.0.1"])).unwrap().narrowed);
        }
        for nothing in [None, at(&[])] {
            let unknown = placed("127.0.0.1", nothing).unwrap();
            assert_eq!((unknown.addresses, unknown.narrowed), (None, false));
        }
    }

    /// Чужой сокет того же порта не выдан за свой, даже если первое чтение не
    /// удалось.
    #[test]
    fn a_socket_of_another_service_is_not_taken_for_our_own() {
        let socket = |number: &str, address: &str| (number.to_string(), address.parse().unwrap());
        let other = socket("1", "172.17.0.1");
        let own = socket("2", "127.0.0.1");
        let after = Some(vec![other.clone(), own.clone()]);
        assert_eq!(
            appeared(Some(vec![other]), after.clone()),
            Some(vec![own.1])
        );
        assert_eq!(appeared(None, after), None);
        assert_eq!(appeared(Some(Vec::new()), None), None);
    }
}
