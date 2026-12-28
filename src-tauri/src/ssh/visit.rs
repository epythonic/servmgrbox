//! Соединение на один визит: обход серверов открывает его, читает и закрывает.
//!
//! В кэш оно не попадает, подключиться второй раз не пробует и времени
//! последнего подключения не меняет: визит — не подключение пользователя. У
//! визита есть срок. libssh2 ждёт ответа до 35 секунд и отмены при этом не
//! замечает, поэтому сторож визита закрывает само сетевое соединение.

use super::connect::Attempt;
use super::pool::{connections, ConnectionUse, Place, Pooled};
use super::{
    profile_key, set_patience, Cancellation, ConnectionFailure, ConnectionStep, Operation,
    SshClient, COMMAND_TIMEOUT,
};
use crate::dial::Entry;
use crate::models::ServerProfile;
use crate::ssh_agent;
use crate::storage::Store;
use crate::AppError;
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Как часто сторож смотрит на отмену и на часы.
const WATCH_PERIOD: Duration = Duration::from_millis(100);
/// Сколько ждать ответа на открытом соединении экранов: закрыть его сторож не
/// может, оно чужое.
const OPEN_CLIENT_WAIT: Duration = Duration::from_secs(10);

/// Если на подпись агента осталось меньше, вход не начинают.
pub(super) const SHORTEST_SIGN_WAIT: Duration = Duration::from_secs(5);

/// Почему визит прекращён.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VisitEnd {
    /// Обход остановил пользователь.
    Cancelled,
    /// Вышел срок.
    Expired,
}

/// Общее у визита и его сторожа.
#[derive(Default)]
struct Shared {
    /// Визит закончился, сторож больше не нужен.
    over: Mutex<bool>,
    wake: Condvar,
    expired: AtomicBool,
    /// Сетевые соединения визита: до сервера или до первого промежуточного.
    sockets: Mutex<Vec<TcpStream>>,
}

impl Shared {
    /// Закрывает соединения визита: ждущее чтение сразу получает ошибку.
    fn cut(&self) {
        let mut sockets = self.sockets.lock().unwrap_or_else(PoisonError::into_inner);
        for socket in sockets.drain(..) {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

/// Сторож визита: следит за сроком и отменой. Пока он жив, визит считается
/// идущей операцией; вместе с ним закрываются соединения визита.
pub(crate) struct VisitWatch {
    stop: Cancellation,
    until: Instant,
    shared: Arc<Shared>,
    _operation: Operation,
}

impl VisitWatch {
    /// Начинает визит, которому отведено `limit`.
    pub(crate) fn start(operation_id: Option<&str>, limit: Duration) -> Self {
        let operation = Operation::begin(operation_id);
        let stop = operation.cancellation().clone();
        let until = Instant::now() + limit;
        let shared = Arc::<Shared>::default();
        thread::spawn({
            let (stop, shared) = (stop.clone(), shared.clone());
            move || loop {
                let over = shared.over.lock().unwrap_or_else(PoisonError::into_inner);
                let (over, _) = shared
                    .wake
                    .wait_timeout_while(over, WATCH_PERIOD, |over| !*over)
                    .unwrap_or_else(PoisonError::into_inner);
                if *over {
                    return;
                }
                drop(over);
                let cancelled = stop.is_requested();
                if !cancelled && Instant::now() < until {
                    continue;
                }
                shared.expired.store(!cancelled, Ordering::SeqCst);
                stop.request();
                return shared.cut();
            }
        });
        Self {
            stop,
            until,
            shared,
            _operation: operation,
        }
    }

    /// Почему визит прекращён; `None` — ещё идёт.
    pub(crate) fn ended(&self) -> Option<VisitEnd> {
        self.stop.is_requested().then(|| {
            if self.shared.expired.load(Ordering::SeqCst) {
                VisitEnd::Expired
            } else {
                VisitEnd::Cancelled
            }
        })
    }

    /// Сколько ждать подписи агента: меньше, чем осталось визиту, чтобы молчание
    /// агента не выглядело молчанием сервера.
    pub(super) fn sign_wait(&self) -> Duration {
        self.until
            .saturating_duration_since(Instant::now())
            .saturating_sub(Duration::from_secs(1))
            .min(ssh_agent::CHECK_WAIT)
    }

    /// Берёт соединение под надзор. Визит могли прекратить, пока оно открывалось.
    pub(super) fn hold(&self, socket: &TcpStream) -> Result<(), AppError> {
        let socket = socket
            .try_clone()
            .map_err(|error| format!("Could not watch the connection: {error}"))?;
        self.shared
            .sockets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(socket);
        if self.ended().is_some() {
            self.shared.cut();
        }
        Ok(())
    }
}

impl Drop for VisitWatch {
    /// Отпускает сторожа. Отметка об остановке заканчивает и поток, который
    /// передаёт данные через промежуточный сервер.
    fn drop(&mut self) {
        *self
            .shared
            .over
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = true;
        self.shared.wake.notify_all();
        self.stop.request();
        self.shared.cut();
    }
}

/// Подключается для визита: один раз и мимо кэша. Соединение живёт не дольше
/// сторожа.
pub(crate) fn connect_for_visit(
    profile: &ServerProfile,
    store: &Store,
    watch: &VisitWatch,
) -> Result<SshClient, AppError> {
    let mut client =
        Attempt::new(store, &watch.stop, Entry::Fresh, Some(watch)).connect(profile)?;
    client.set_cancellation(watch.stop.clone());
    Ok(client)
}

/// Подключён ли пользователь к этому серверу.
pub(crate) fn is_open(profile: &ServerProfile) -> bool {
    connections().is_open(screens(profile, &profile_key(profile)))
}

/// Место соединения экранов этого сервера.
fn screens<'a>(profile: &'a ServerProfile, profile_key: &'a str) -> Place<'a> {
    Place {
        server_id: &profile.id,
        purpose: ConnectionUse::Screens,
        profile_key,
    }
}

/// Выполняет чтение визита по соединению, которое уже открыл пользователь.
/// `None` — такого соединения нет или оно не отвечает; мёртвое закрывается, а
/// заново его здесь не открывают.
pub(crate) fn with_open_client<T>(
    profile: &ServerProfile,
    watch: &VisitWatch,
    work: impl FnOnce(&mut SshClient) -> Result<T, AppError>,
) -> Option<Result<T, AppError>> {
    let key = profile_key(profile);
    let mut lease = match connections().lease_open(screens(profile, &key), &watch.stop) {
        Ok(lease) => lease?,
        Err(cancelled) => return Some(Err(cancelled)),
    };
    let client = lease.client();
    match client.answers(&watch.stop) {
        Ok(true) => {}
        Ok(false) => {
            lease.discard();
            return None;
        }
        Err(cancelled) => return Some(Err(cancelled)),
    }
    client.set_cancellation(watch.stop.clone());
    set_patience(&client.session, OPEN_CLIENT_WAIT);
    let result = work(client);
    set_patience(&client.session, COMMAND_TIMEOUT);
    client.clear_cancellation();
    Some(result)
}

/// Вопрос о ключе сервера вместо соединения.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct HostKeyQuestion {
    /// Чей ключ: сервера или промежуточного.
    pub server_id: String,
    /// Ключ не совпал с записанным, а не встречен впервые.
    pub changed: bool,
}

/// Читает вопрос о ключе из ошибки подключения; `None` — ошибка о другом.
pub(crate) fn host_key_question(error: &AppError) -> Option<HostKeyQuestion> {
    let (server_id, changed) = match error {
        AppError::HostKeyUnknown(key) => (&key.server_id, false),
        AppError::HostKeyMismatch(key) => (&key.server_id, true),
        _ => return None,
    };
    Some(HostKeyQuestion {
        server_id: server_id.clone(),
        changed,
    })
}

/// Сервер принял соединение, но за время визита так и не впустил.
pub(crate) fn too_slow(profile: &ServerProfile) -> ConnectionFailure {
    ConnectionFailure::new(ConnectionStep::Timeout, profile, "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::cancel_operation;
    use std::io::Read;
    use std::net::TcpListener;

    /// Сторож закрывает соединение, которое ждёт ответа, и отличает срок от
    /// отмены.
    #[test]
    fn a_silent_server_is_left_in_time() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        for cancelled in [false, true] {
            let id = format!("visit-{cancelled}");
            let limit = Duration::from_millis(if cancelled { 60_000 } else { 300 });
            let watch = VisitWatch::start(Some(&id), limit);
            assert_eq!(watch.ended(), None);
            let mut socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let _silent = listener.accept().unwrap();
            watch.hold(&socket).unwrap();
            if cancelled {
                cancel_operation(&id);
            }
            let began = Instant::now();
            assert!(!matches!(socket.read(&mut [0; 8]), Ok(size) if size > 0));
            assert!(began.elapsed() < Duration::from_secs(5));
            let end = if cancelled {
                VisitEnd::Cancelled
            } else {
                VisitEnd::Expired
            };
            assert_eq!(watch.ended(), Some(end));
            // Соединение, открытое после срока, закрывается сразу.
            let mut late = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let _silent = listener.accept().unwrap();
            watch.hold(&late).unwrap();
            assert!(!matches!(late.read(&mut [0; 8]), Ok(size) if size > 0));
        }
    }

    /// Вопрос о ключе называет сервер, а чужой текст вопросом не становится.
    #[test]
    fn a_host_key_question_names_its_server() {
        let unknown = AppError::unknown_key_of("gate");
        let changed = AppError::changed_key_of("gate");
        for (error, changed) in [(unknown, false), (changed, true)] {
            let server_id = "gate".to_string();
            assert_eq!(
                host_key_question(&error),
                Some(HostKeyQuestion { server_id, changed })
            );
        }
        let said = serde_json::to_string(&AppError::unknown_key_of("gate")).unwrap();
        assert_eq!(host_key_question(&said.into()), None);
    }
}
