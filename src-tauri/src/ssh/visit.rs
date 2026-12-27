//! Соединение на один визит: обход серверов открывает его, читает и закрывает.
//!
//! В кэш оно не попадает, подключиться второй раз не пробует и времени
//! последнего подключения не меняет: визит — не подключение пользователя. У
//! визита есть срок. libssh2 ждёт ответа до 35 секунд и отмены при этом не
//! замечает, поэтому сторож визита закрывает само сетевое соединение.

use super::*;
use std::net::Shutdown;
use std::sync::Condvar;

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
    stop: Arc<AtomicBool>,
    until: Instant,
    shared: Arc<Shared>,
    _operation: Option<OperationHandle>,
}

impl VisitWatch {
    /// Начинает визит, которому отведено `limit`.
    pub(crate) fn start(operation_id: Option<&str>, limit: Duration) -> Self {
        let operation = begin_operation(operation_id);
        let stop = operation
            .as_ref()
            .map(OperationHandle::cancellation)
            .unwrap_or_default();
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
                let cancelled = stop.load(Ordering::SeqCst);
                if !cancelled && Instant::now() < until {
                    continue;
                }
                shared.expired.store(!cancelled, Ordering::SeqCst);
                stop.store(true, Ordering::SeqCst);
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
        self.stop.load(Ordering::SeqCst).then(|| {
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
    pub(super) fn hold(&self, socket: &TcpStream) -> Result<(), String> {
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
        self.stop.store(true, Ordering::SeqCst);
        self.shared.cut();
    }
}

/// Подключается для визита: один раз и мимо кэша. Соединение живёт не дольше
/// сторожа.
pub(crate) fn connect_for_visit(
    profile: &ServerProfile,
    store: &Store,
    watch: &VisitWatch,
) -> Result<SshClient, String> {
    let mut client = SshClient::connect_profile(
        profile,
        Some(&watch.stop),
        store,
        &mut Vec::new(),
        Entry::Fresh,
        Some(watch),
    )?;
    client.set_cancellation(Some(watch.stop.clone()));
    Ok(client)
}

/// Открытое пользователем соединение экранов этого сервера.
fn open_client(profile: &ServerProfile) -> Option<Arc<Mutex<SshClient>>> {
    connections()
        .lock()
        .ok()?
        .reusable(&profile.id, ConnectionUse::Screens, &profile_key(profile))
}

/// Подключён ли пользователь к этому серверу.
pub(crate) fn is_open(profile: &ServerProfile) -> bool {
    open_client(profile).is_some()
}

/// Выполняет чтение визита по соединению, которое уже открыл пользователь.
/// `None` — такого соединения нет или оно не отвечает; мёртвое убирается из кэша, а
/// заново его здесь не открывают.
pub(crate) fn with_open_client<T>(
    profile: &ServerProfile,
    watch: &VisitWatch,
    work: impl FnOnce(&mut SshClient) -> Result<T, String>,
) -> Option<Result<T, String>> {
    let shared = open_client(profile)?;
    let mut client = match lock_client(&shared, Some(&watch.stop)) {
        Ok(client) => client,
        Err(error) if error == OPERATION_CANCELLED => return Some(Err(error)),
        Err(_) => return None,
    };
    client.set_cancellation(Some(watch.stop.clone()));
    client
        .session
        .set_timeout(OPEN_CLIENT_WAIT.as_millis() as u32);
    let answers = client
        .exec_with_input_limited_timeout(":", None, Some(1024), CONNECTION_PROBE_TIMEOUT)
        .is_ok_and(|output| output.exit_code == 0);
    let result = if answers {
        Some(work(&mut client))
    } else {
        watch
            .ended()
            .is_some()
            .then(|| Err(OPERATION_CANCELLED.to_string()))
    };
    client
        .session
        .set_timeout(COMMAND_TIMEOUT.as_millis() as u32);
    client.clear_cancellation();
    drop(client);
    if result.is_none() {
        invalidate_cached(
            &profile.id,
            ConnectionUse::Screens,
            &profile_key(profile),
            &shared,
        );
    }
    result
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
pub(crate) fn host_key_question(error: &str) -> Option<HostKeyQuestion> {
    /// То, что нужно визиту из данных вопроса.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Payload {
        server_id: String,
    }
    let (payload, changed) = match error.strip_prefix(HOST_KEY_UNKNOWN) {
        Some(payload) => (payload, false),
        None => (error.strip_prefix(HOST_KEY_MISMATCH)?, true),
    };
    let Payload { server_id } = serde_json::from_str(payload).ok()?;
    Some(HostKeyQuestion { server_id, changed })
}

/// Сервер принял соединение, но за время визита так и не впустил.
pub(crate) fn too_slow(profile: &ServerProfile) -> ConnectionFailure {
    ConnectionFailure::new(ConnectionStep::Timeout, profile, "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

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
                cancel_operation(&id).unwrap();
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
        let unknown = format!("{HOST_KEY_UNKNOWN}{}", json!({ "serverId": "gate" }));
        let changed = format!("{HOST_KEY_MISMATCH}{}", json!({ "serverId": "gate" }));
        for (error, changed) in [(unknown, false), (changed, true)] {
            let server_id = "gate".to_string();
            assert_eq!(
                host_key_question(&error),
                Some(HostKeyQuestion { server_id, changed })
            );
        }
        assert_eq!(
            host_key_question("Could not connect: HOST_KEY_UNKNOWN:{}"),
            None
        );
    }
}
