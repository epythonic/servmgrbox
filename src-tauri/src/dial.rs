//! Соединение с сервером до начала SSH: какие адреса есть у имени, в каком
//! порядке их пробовать и с какого порта этого компьютера.
//!
//! Здесь же память о недавно отклонённых входах: по ней объясняется сервер,
//! который закрывает соединения до приветствия.

use crate::AppError;
use rand::Rng;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::io::{Error, ErrorKind};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Сколько ждать соединения со всеми адресами вместе.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
/// Как часто, ожидая адреса имени, проверять отмену.
const RESOLVE_CHECK: Duration = Duration::from_millis(50);
/// Из какого промежутка берётся случайный порт этого компьютера: он отведён для
/// временных портов (RFC 6335).
const RANDOM_PORTS: std::ops::RangeInclusive<u16> = 49152..=65535;
/// Сколько случайных портов пробовать, если они заняты.
const RANDOM_PORT_TRIES: u32 = 10;
/// Сколько помнить отклонённый вход. Дольше OpenSSH по умолчанию адрес не
/// наказывает (`PerSourcePenalties`, `max:10m`).
const REJECTION_MEMORY: Duration = Duration::from_secs(600);

/// Как прийти на сервер.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    /// Подключение по имени: пробуются все его адреса, порт выбирает система.
    Fresh,
    /// Проверка доступа: на тот же адрес, что и у открытого соединения. Успех на
    /// другом адресе ничего бы не доказал: правило могло закрыть только IPv6.
    /// Порт случаен: система выдаёт их подряд, и два соединения с соседних
    /// портов ошиблись бы вместе (`firewall/enable.rs`).
    Again(SocketAddr),
}

/// Почему соединения нет.
#[derive(Debug)]
pub(crate) enum DialFailure {
    /// Адрес по имени не найден.
    Unresolved(String),
    /// Не ответил ни один адрес. Если их было несколько, в тексте названы все.
    Unreachable(ErrorKind, String),
    /// Пробовать дальше не разрешили: операцию отменили.
    Stopped(AppError),
}

/// Соединяется с сервером и называет адрес, по которому это удалось.
/// `may_continue` спрашивают перед каждой попыткой.
pub(crate) fn dial(
    host: &str,
    port: u16,
    entry: Entry,
    may_continue: impl Fn() -> Result<(), AppError>,
) -> Result<(TcpStream, SocketAddr), DialFailure> {
    let addresses = match entry {
        Entry::Again(address) => vec![address],
        Entry::Fresh => resolve(format!("{host}:{port}"), &may_continue)?,
    };
    try_each(
        &addresses,
        CONNECT_TIMEOUT,
        may_continue,
        |address, time| match entry {
            Entry::Fresh => TcpStream::connect_timeout(address, time),
            Entry::Again(_) => connect_from(address, time, random_port),
        },
    )
}

/// Находит адреса имени. Система ищет их сколько захочет и прервать себя не даёт,
/// поэтому ждёт её отдельный поток: отменённая операция его бросает.
fn resolve(
    name: String,
    may_continue: impl Fn() -> Result<(), AppError>,
) -> Result<Vec<SocketAddr>, DialFailure> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let found = name.to_socket_addrs().map(Iterator::collect);
        // Ответ, которого уже не ждут, никому не нужен.
        let _ = sender.send(found);
    });
    loop {
        may_continue().map_err(DialFailure::Stopped)?;
        match receiver.recv_timeout(RESOLVE_CHECK) {
            Ok(found) => {
                return found.map_err(|error: Error| DialFailure::Unresolved(error.to_string()))
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(DialFailure::Unresolved(String::new()))
            }
        }
    }
}

/// Пробует адреса по порядку до первого ответившего. Адресу, за которым есть
/// другие, достаётся треть оставшегося времени: молчащий IPv6 не съедает весь
/// срок.
fn try_each<T>(
    addresses: &[SocketAddr],
    timeout: Duration,
    may_continue: impl Fn() -> Result<(), AppError>,
    mut connect: impl FnMut(&SocketAddr, Duration) -> Result<T, Error>,
) -> Result<(T, SocketAddr), DialFailure> {
    let deadline = Instant::now() + timeout;
    let mut failures = Vec::new();
    for (index, address) in addresses.iter().enumerate() {
        may_continue().map_err(DialFailure::Stopped)?;
        let left = deadline.saturating_duration_since(Instant::now());
        let share = if index + 1 == addresses.len() {
            left
        } else {
            left / 3
        };
        // Нулевой срок система не принимает.
        match connect(address, share.max(Duration::from_millis(1))) {
            Ok(connected) => return Ok((connected, *address)),
            Err(error) => failures.push((*address, error)),
        }
    }
    Err(name_failure(&failures))
}

/// Одна причина на все адреса: самая определённая из них. Отказ значит, что
/// компьютер на месте, а порт закрыт; молчание говорит больше, чем отсутствие
/// пути.
fn name_failure(failures: &[(SocketAddr, Error)]) -> DialFailure {
    let certainty = |kind: ErrorKind| match kind {
        ErrorKind::ConnectionRefused => 0,
        ErrorKind::TimedOut => 1,
        _ => 2,
    };
    let kinds = failures.iter().map(|(_, error)| error.kind());
    let Some(kind) = kinds.min_by_key(|kind| certainty(*kind)) else {
        return DialFailure::Unresolved(String::new());
    };
    let text = match failures {
        [(_, error)] => error.to_string(),
        several => several
            .iter()
            .map(|(address, error)| format!("{}: {error}", address.ip()))
            .collect::<Vec<_>>()
            .join("; "),
    };
    DialFailure::Unreachable(kind, text)
}

/// Случайный порт этого компьютера; свободен ли он, неизвестно.
fn random_port() -> u16 {
    rand::thread_rng().gen_range(RANDOM_PORTS)
}

/// Соединяется с порта, который называет `next_port`. Занятый порт заменяется
/// следующим; если свободного не нашлось, порт выбирает система: проверка
/// доступа не должна срываться из-за порта.
fn connect_from(
    address: &SocketAddr,
    timeout: Duration,
    mut next_port: impl FnMut() -> u16,
) -> std::io::Result<TcpStream> {
    for _ in 0..RANDOM_PORT_TRIES {
        let port = next_port();
        let local: SocketAddr = if address.is_ipv4() {
            (Ipv4Addr::UNSPECIFIED, port).into()
        } else {
            (Ipv6Addr::UNSPECIFIED, port).into()
        };
        let socket = Socket::new(
            Domain::for_address(*address),
            Type::STREAM,
            Some(Protocol::TCP),
        )?;
        if socket.bind(&local.into()).is_err() {
            continue;
        }
        match socket.connect_timeout(&(*address).into(), timeout) {
            // Порт свободен, но прежнее соединение с него к этому же адресу
            // система ещё помнит.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::AddrInUse | ErrorKind::AddrNotAvailable
                ) => {}
            result => return result.map(|()| socket.into()),
        }
    }
    TcpStream::connect_timeout(address, timeout)
}

/// Каким путём приходят на сервер. Одного адреса мало: `localhost:22` за двумя
/// промежуточными серверами — два разных компьютера, а сервер наказывает адрес,
/// с которого к нему пришли.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Route {
    /// Профиль промежуточного сервера; `None` при прямом подключении.
    pub jump: Option<String>,
    pub host: String,
    pub port: u16,
}

/// Серверы, которые недавно отклонили вход из этого приложения, и когда.
#[derive(Default)]
struct Rejections(HashMap<Route, Instant>);

impl Rejections {
    /// Запоминает исход входа: удачный стирает память об отклонённых.
    fn note(&mut self, server: Route, rejected: bool, now: Instant) {
        self.0
            .retain(|_, at| now.saturating_duration_since(*at) < REJECTION_MEMORY);
        if rejected {
            self.0.insert(server, now);
        } else {
            self.0.remove(&server);
        }
    }

    /// Отклонял ли сервер вход недавно.
    fn recent(&self, server: &Route, now: Instant) -> bool {
        self.0
            .get(server)
            .is_some_and(|at| now.saturating_duration_since(*at) < REJECTION_MEMORY)
    }
}

/// Память приложения об отклонённых входах.
static REJECTIONS: LazyLock<Mutex<Rejections>> = LazyLock::new(Mutex::default);

/// Запоминает, отклонил ли сервер вход.
pub(crate) fn note_login(server: Route, rejected: bool) {
    let mut rejections = REJECTIONS.lock().unwrap_or_else(PoisonError::into_inner);
    rejections.note(server, rejected, Instant::now());
}

/// Отклонял ли этот сервер вход из приложения в последние десять минут.
pub(crate) fn was_rejected_recently(server: Route) -> bool {
    let rejections = REJECTIONS.lock().unwrap_or_else(PoisonError::into_inner);
    rejections.recent(&server, Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::net::TcpListener;

    /// Адреса из текста.
    fn addresses(list: &[&str]) -> Vec<SocketAddr> {
        list.iter()
            .map(|address| address.parse().unwrap())
            .collect()
    }

    /// Перебор кончается на первом ответившем адресе, а молчащий не забирает всё
    /// время.
    #[test]
    fn the_next_address_is_tried_when_the_first_is_silent() {
        let list = addresses(&["[2001:db8::1]:22", "192.0.2.1:22", "192.0.2.2:22"]);
        let shares = RefCell::new(Vec::new());
        let (_, address) = try_each(
            &list,
            Duration::from_secs(12),
            || Ok(()),
            |address, share| {
                shares.borrow_mut().push(share.as_secs_f32().round() as u32);
                match address {
                    SocketAddr::V6(_) => Err(Error::from(ErrorKind::TimedOut)),
                    SocketAddr::V4(_) => Ok(()),
                }
            },
        )
        .unwrap();
        assert_eq!(address, list[1]);
        assert_eq!(*shares.borrow(), [4, 4]);
        // Единственному адресу достаётся весь срок.
        let _ = try_each(
            &list[..1],
            Duration::from_secs(12),
            || Ok(()),
            |_, share| {
                shares.borrow_mut().push(share.as_secs_f32().round() as u32);
                Ok(())
            },
        );
        assert_eq!(shares.borrow().last(), Some(&12));
    }

    /// Причина одна и самая определённая, а в подробности названы все адреса.
    #[test]
    fn a_failure_names_every_address() {
        let list = addresses(&["[2001:db8::1]:22", "192.0.2.1:22"]);
        let mut kinds = [ErrorKind::ConnectionRefused, ErrorKind::HostUnreachable].into_iter();
        let failure = try_each(
            &list,
            Duration::from_secs(1),
            || Ok(()),
            |_, _| Err::<(), _>(Error::from(kinds.next().unwrap())),
        );
        let Err(DialFailure::Unreachable(kind, text)) = failure else {
            panic!("{failure:?}");
        };
        assert_eq!(kind, ErrorKind::ConnectionRefused);
        assert!(
            text.contains("2001:db8::1: ") && text.contains("; 192.0.2.1: "),
            "{text}"
        );
        // У одного адреса подробность прежняя: он и так назван в причине.
        let single = name_failure(&[(list[1], Error::from(ErrorKind::TimedOut))]);
        assert!(
            matches!(single, DialFailure::Unreachable(ErrorKind::TimedOut, text) if !text.contains("192"))
        );
        assert!(matches!(name_failure(&[]), DialFailure::Unresolved(_)));
    }

    /// Отменённая операция следующего адреса не пробует.
    #[test]
    fn a_cancelled_dial_stops_between_addresses() {
        let list = addresses(&["192.0.2.1:22", "192.0.2.2:22"]);
        let tried = RefCell::new(0);
        let failure = try_each(
            &list,
            Duration::from_secs(1),
            || {
                if *tried.borrow() == 0 {
                    Ok(())
                } else {
                    Err("stop".into())
                }
            },
            |_, _| {
                *tried.borrow_mut() += 1;
                Err::<(), _>(Error::from(ErrorKind::TimedOut))
            },
        );
        assert!(
            matches!(failure, Err(DialFailure::Stopped(text)) if text == AppError::from("stop"))
        );
        assert_eq!(*tried.borrow(), 1);
    }

    /// Проверка доступа идёт на адрес открытого соединения, а не по имени.
    #[test]
    fn a_check_goes_to_the_address_of_the_open_connection() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let (_open, reached) = dial("servmgrbox-test.invalid", 22, Entry::Again(address), || {
            Ok(())
        })
        .unwrap();
        assert_eq!(reached, address);
        let failure = dial("servmgrbox-test.invalid", 22, Entry::Fresh, || Ok(()));
        assert!(matches!(failure, Err(DialFailure::Unresolved(_))));
    }

    /// У `localhost` бывает два адреса, а слушает только один: соединение
    /// находит его.
    #[test]
    fn a_name_with_two_addresses_is_reached() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let (_open, reached) = dial("localhost", address.port(), Entry::Fresh, || Ok(())).unwrap();
        assert_eq!(reached, address);
    }

    /// Соединение приходит со случайного порта, а занятый порт заменяется
    /// следующим.
    #[test]
    fn a_connection_comes_from_a_random_free_port() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let from = |next: &mut dyn FnMut() -> u16| {
            let stream = connect_from(&address, Duration::from_secs(5), next).unwrap();
            let (_, peer) = listener.accept().unwrap();
            assert_eq!(peer.port(), stream.local_addr().unwrap().port());
            (stream, peer.port())
        };
        let (_open, first) = from(&mut random_port);
        assert!(RANDOM_PORTS.contains(&first), "{first}");
        // Порт первого соединения ещё занят.
        let mut asked = 0;
        let (_second, port) = from(&mut || {
            asked += 1;
            if asked == 1 {
                first
            } else {
                random_port()
            }
        });
        assert!(asked > 1 && port != first && RANDOM_PORTS.contains(&port));
        // Свободного не нашлось: порт выбирает система.
        let (_third, port) = from(&mut || first);
        assert_ne!(port, first);
    }

    /// Причина сбоя называется так же, откуда бы ни взялся порт.
    #[test]
    fn a_refused_connection_is_named_alike_from_any_port() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let error = connect_from(&address, Duration::from_secs(5), random_port).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::ConnectionRefused);
    }

    /// Отклонённый вход помнится десять минут или до удачного, и только у своего
    /// сервера: тот же адрес за другим промежуточным — другой компьютер.
    #[test]
    fn a_rejected_login_is_remembered_for_a_while() {
        let route = |jump: Option<&str>, host: &str, port| Route {
            jump: jump.map(str::to_string),
            host: host.to_string(),
            port,
        };
        let web = route(Some("gate-a"), "localhost", 22);
        let mut rejections = Rejections::default();
        let now = Instant::now();
        rejections.note(web.clone(), true, now);
        assert!(rejections.recent(&web, now + Duration::from_secs(599)));
        assert!(!rejections.recent(&web, now + Duration::from_secs(600)));
        for other in [
            route(Some("gate-a"), "localhost", 2222),
            route(Some("gate-a"), "db", 22),
            route(Some("gate-b"), "localhost", 22),
            route(None, "localhost", 22),
        ] {
            assert!(!rejections.recent(&other, now), "{other:?}");
        }
        rejections.note(web.clone(), false, now);
        assert!(!rejections.recent(&web, now));
    }
}
