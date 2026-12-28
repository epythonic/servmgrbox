//! Туннели через SSH: локальная и обратная пересылка порта, прокси SOCKS5.
//!
//! У каждого запущенного туннеля свой поток: он принимает соединения, следит
//! за связью и меняет состояние. Каждое соединение обслуживает отдельный
//! поток, поэтому медленный клиент не задерживает остальных. Работающим туннель
//! назван, только когда порт слушается и вход на сервер выполнен.

mod check;
mod local;
mod models;
mod pump;
mod records;
mod remote;
mod sessions;
mod socks;

pub use self::check::check;
pub(crate) use self::records::{get, list};

pub(crate) use self::models::*;
use self::sessions::lock;
use crate::crash::{survive, CRASHED};
use crate::ssh::{begin_operation, finish_operation, OperationHandle, SshClient};
use crate::storage::Store;
use crate::tunnel_failure::{TunnelFailure, TunnelReason};
use crate::AppError;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Пауза между проверками, нет ли нового соединения.
const ACCEPT_PAUSE: Duration = Duration::from_millis(40);
/// Как часто сообщать, сколько соединений открыто.
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);
/// Сколько ждать, пока туннель освободит порт.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// Паузы перед попытками восстановить связь; последняя повторяется.
const RETRY_PAUSES: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];
/// Связь, прожившая столько, снова начинает с короткой паузы.
const STEADY_AFTER: Duration = Duration::from_secs(60);

/// Кому сообщать о переменах.
type Listener = Box<dyn Fn(TunnelReport) + Send + Sync>;
static LISTENER: OnceLock<Listener> = OnceLock::new();
/// Номер последнего изменения.
static REVISION: AtomicU64 = AtomicU64::new(0);
/// Туннели, которые запускались с начала работы приложения, по идентификатору.
static TUNNELS: OnceLock<Mutex<HashMap<String, Arc<Shared>>>> = OnceLock::new();
/// Замена прежнего запуска новым: две сразу перепутали бы, кто держит порт.
static REPLACING: Mutex<()> = Mutex::new(());

/// Общий список туннелей.
fn tunnels() -> &'static Mutex<HashMap<String, Arc<Shared>>> {
    TUNNELS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Назначает того, кому сообщать о каждой перемене состояния. Вызывается один
/// раз при запуске приложения.
pub(crate) fn on_change(listener: impl Fn(TunnelReport) + Send + Sync + 'static) {
    let _ = LISTENER.set(Box::new(listener));
}

/// Время в миллисекундах от 1970 года.
fn now() -> i64 {
    Utc::now().timestamp_millis()
}

/// Адрес с портом: IPv6 берётся в скобки.
fn endpoint(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Почему туннель закончился не по просьбе пользователя.
#[derive(Debug)]
enum End {
    Failed(TunnelFailure),
    /// Нужен ответ пользователя: ключ сервера или мастер-пароль. Ошибка с
    /// пометкой уходит в интерфейс, и он задаёт вопрос.
    Question(AppError),
}

impl From<TunnelFailure> for End {
    fn from(failure: TunnelFailure) -> Self {
        Self::Failed(failure)
    }
}

impl End {
    /// Разбирает ошибку подключения.
    fn question_or_failure(error: AppError) -> Self {
        match error {
            AppError::ConnectionFailed(_) | AppError::Message { .. } => {
                Self::Failed(TunnelFailure::from_connection(&error))
            }
            question => Self::Question(question),
        }
    }
}

/// Где туннель слушает на самом деле.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listening {
    addresses: Option<Vec<String>>,
    narrowed: bool,
}

/// Состояние, каким его меняет поток туннеля. Число соединений и последний
/// отказ лежат отдельно: их меняют потоки соединений.
#[derive(Clone, Debug)]
enum Phase {
    Stopped,
    Starting,
    Running {
        since: i64,
        listening: Listening,
    },
    Reconnecting {
        failure: TunnelFailure,
        retry_at: i64,
    },
    Failed(TunnelFailure),
}

/// Что меняется вместе под одним замком.
struct Progress {
    phase: Phase,
    revision: u64,
    /// Поток туннеля закончился, порт свободен.
    finished: bool,
    /// Вопрос, без ответа на который запуск не состоялся.
    question: Option<AppError>,
    last_refusal: Option<TunnelRefusal>,
    /// Когда о туннеле сообщали последний раз.
    told_at: Instant,
    /// С тех пор изменилось число соединений или последний отказ.
    changed: bool,
}

/// Один запуск туннеля: настройки, просьба остановиться и состояние.
struct Shared {
    config: TunnelConfig,
    wanted: AtomicBool,
    connections: AtomicUsize,
    progress: Mutex<Progress>,
    /// Будит тех, кто ждёт перемены состояния.
    moved: Condvar,
}

impl Shared {
    /// Новый запуск.
    fn new(config: TunnelConfig) -> Self {
        Self {
            config,
            wanted: AtomicBool::new(true),
            connections: AtomicUsize::new(0),
            progress: Mutex::new(Progress {
                phase: Phase::Starting,
                revision: next_revision(),
                finished: false,
                question: None,
                last_refusal: None,
                told_at: Instant::now(),
                changed: false,
            }),
            moved: Condvar::new(),
        }
    }

    /// Нужен ли туннель ещё.
    fn is_wanted(&self) -> bool {
        self.wanted.load(Ordering::SeqCst)
    }

    /// Состояние для интерфейса.
    fn report(&self, progress: &Progress) -> TunnelReport {
        TunnelReport {
            id: self.config.id.clone(),
            server_id: self.config.server_id.clone(),
            revision: progress.revision,
            state: match progress.phase.clone() {
                Phase::Stopped => TunnelState::Stopped,
                Phase::Starting => TunnelState::Starting,
                Phase::Running { since, listening } => TunnelState::Running {
                    since,
                    connections: self.connections.load(Ordering::SeqCst),
                    listens: listening.addresses,
                    narrowed: listening.narrowed,
                    last_refusal: progress.last_refusal.clone(),
                },
                Phase::Reconnecting { failure, retry_at } => {
                    TunnelState::Reconnecting { failure, retry_at }
                }
                Phase::Failed(failure) => TunnelState::Failed { failure },
            },
        }
    }

    /// Меняет состояние и сообщает о нём.
    fn change(&self, change: impl FnOnce(&mut Progress)) {
        let report = {
            let mut progress = lock(&self.progress);
            change(&mut progress);
            progress.revision = next_revision();
            progress.told_at = Instant::now();
            progress.changed = false;
            self.report(&progress)
        };
        self.moved.notify_all();
        if let Some(listener) = LISTENER.get() {
            listener(report);
        }
    }

    /// Туннелем можно пользоваться.
    fn running(&self, listening: Listening) {
        self.change(|progress| {
            progress.phase = Phase::Running {
                since: now(),
                listening,
            };
        });
    }

    /// Сообщает о числе соединений и последнем отказе, если они изменились, но
    /// не чаще раза в секунду. Вызывает поток туннеля.
    fn refresh(&self) {
        let due = {
            let progress = lock(&self.progress);
            progress.changed && progress.told_at.elapsed() >= REFRESH_INTERVAL
        };
        if due {
            self.change(|_| {});
        }
    }

    /// Считает соединение открытым, пока живо возвращённое значение.
    fn connection(&self) -> OpenConnection<'_> {
        self.connections.fetch_add(1, Ordering::SeqCst);
        lock(&self.progress).changed = true;
        OpenConnection(self)
    }

    /// Запоминает соединение, которое не состоялось.
    fn refused(&self, host: &str, port: u16, reason: TunnelRefusalReason, detail: String) {
        let mut progress = lock(&self.progress);
        progress.last_refusal = Some(TunnelRefusal {
            at: now(),
            target: endpoint(host, port),
            reason,
            detail,
        });
        progress.changed = true;
    }

    /// Ждёт, пока `done` не станет верным, но не дольше `limit`; возвращает,
    /// дождался ли.
    fn wait(&self, limit: Duration, done: impl Fn(&Progress) -> bool) -> bool {
        let (_guard, outcome) = self
            .moved
            .wait_timeout_while(lock(&self.progress), limit, |progress| !done(progress))
            .unwrap_or_else(PoisonError::into_inner);
        !outcome.timed_out()
    }

    /// Просит остановиться и ждёт, пока порт освободится.
    fn stop(&self) -> Result<(), AppError> {
        self.wanted.store(false, Ordering::SeqCst);
        if self.wait(STOP_TIMEOUT, |progress| progress.finished) {
            Ok(())
        } else {
            Err(TunnelFailure::at(
                TunnelReason::StillStopping,
                endpoint(&self.config.bind_host, self.config.bind_port),
                "",
            )
            .into())
        }
    }
}

/// Открытое соединение в счёте туннеля.
struct OpenConnection<'a>(&'a Shared);

impl Drop for OpenConnection<'_> {
    /// Соединение закончилось.
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, Ordering::SeqCst);
        lock(&self.0.progress).changed = true;
    }
}

/// Следующий номер изменения.
fn next_revision() -> u64 {
    REVISION.fetch_add(1, Ordering::SeqCst) + 1
}

/// Запускает сохранённый туннель; работающий запускается заново.
pub(crate) fn start_saved(
    store: &Store,
    id: &str,
    operation_id: Option<&str>,
) -> Result<TunnelReport, AppError> {
    let tunnel = get(store, id)?;
    let operation = begin_operation(operation_id);
    let cancelled = operation.as_ref().map(OperationHandle::cancellation);
    let result = start(store, tunnel, cancelled.as_deref());
    finish_operation(operation);
    result
}

/// Запускает туннель и отвечает, когда им можно пользоваться или стало ясно,
/// что нельзя. Прежний запуск останавливается. Ошибка — только вопрос
/// пользователю, отмена и порт, который не освободился.
pub(crate) fn start(
    store: &Store,
    config: TunnelConfig,
    cancelled: Option<&AtomicBool>,
) -> Result<TunnelReport, AppError> {
    let shared = {
        let _turn = lock(&REPLACING);
        stop(&config.id)?;
        let shared = Arc::new(Shared::new(config));
        lock(tunnels()).insert(shared.config.id.clone(), shared.clone());
        shared
    };
    shared.change(|_| {});
    let (thread_shared, thread_store) = (shared.clone(), store.clone());
    thread::spawn(move || {
        let result = survive(|| match thread_shared.config.kind {
            TunnelKind::Remote => remote::run(&thread_shared, &thread_store),
            TunnelKind::Local | TunnelKind::Socks => local::run(&thread_shared, &thread_store),
        })
        .unwrap_or_else(|| {
            Err(End::Failed(TunnelFailure {
                detail: CRASHED.to_string(),
                ..TunnelFailure::new(TunnelReason::Other)
            }))
        });
        thread_shared.change(|progress| {
            progress.phase = match result {
                // Причина сбоя, случившегося во время остановки, уже не нужна.
                Err(End::Failed(failure)) if thread_shared.is_wanted() => Phase::Failed(failure),
                Err(End::Question(question)) => {
                    progress.question = Some(question);
                    Phase::Stopped
                }
                _ => Phase::Stopped,
            };
            progress.finished = true;
        });
    });
    while !shared.wait(ACCEPT_PAUSE, |progress| {
        !matches!(progress.phase, Phase::Starting)
    }) {
        if cancelled.is_some_and(|cancelled| cancelled.load(Ordering::SeqCst)) {
            shared.stop()?;
            return Err(AppError::CANCELLED);
        }
    }
    let mut progress = lock(&shared.progress);
    match progress.question.take() {
        Some(question) => Err(question),
        None => Ok(shared.report(&progress)),
    }
}

/// Останавливает туннель и ждёт, пока освободится порт. Его соединения
/// закрываются вместе с ним. Не запущенный туннель — не ошибка.
pub fn stop(id: &str) -> Result<(), AppError> {
    let shared = lock(tunnels()).get(id).cloned();
    shared.map_or(Ok(()), |shared| shared.stop())
}

/// Проверяет поля формы и сохраняет туннель. Работающий продолжает работать с
/// прежними настройками, пока его не запустят снова.
pub(crate) fn save(store: &Store, input: &TunnelInput) -> Result<TunnelConfig, AppError> {
    let tunnel = check(input)?;
    records::write(store, &tunnel)?;
    Ok(tunnel)
}

/// Останавливает туннель и удаляет его.
pub(crate) fn delete(store: &Store, id: &str) -> Result<(), AppError> {
    forget(id)?;
    records::erase(store, id)
}

/// Останавливает туннель, который удаляют, и забывает о нём.
pub fn forget(id: &str) -> Result<(), AppError> {
    stop(id)?;
    lock(tunnels()).remove(id);
    Ok(())
}

/// Останавливает туннели, подходящие под условие: сначала просит всех, потом
/// ждёт, но не дольше `limit` на всех вместе. Опоздавший ждёт ответа зависшего
/// сервера; он закончится сам, и держать из-за него отключение нельзя.
fn stop_where(limit: Duration, matching: impl Fn(&TunnelConfig) -> bool) {
    let found: Vec<Arc<Shared>> = lock(tunnels())
        .values()
        .filter(|shared| matching(&shared.config))
        .cloned()
        .collect();
    for shared in &found {
        shared.wanted.store(false, Ordering::SeqCst);
    }
    let until = Instant::now() + limit;
    for shared in &found {
        shared.wait(
            until.saturating_duration_since(Instant::now()),
            |progress| progress.finished,
        );
    }
}

/// Останавливает туннели сервера.
pub fn stop_server(server_id: &str) {
    stop_where(STOP_TIMEOUT, |config| config.server_id == server_id);
}

/// Состояния туннелей в том же порядке. Не запускавшийся туннель остановлен.
pub(crate) fn states(configs: &[TunnelConfig]) -> Vec<TunnelReport> {
    let known = lock(tunnels()).clone();
    configs
        .iter()
        .map(|config| match known.get(&config.id) {
            Some(shared) => shared.report(&lock(&shared.progress)),
            None => TunnelReport {
                id: config.id.clone(),
                server_id: config.server_id.clone(),
                revision: 0,
                state: TunnelState::Stopped,
            },
        })
        .collect()
}

/// Входит на сервер в отдельном потоке, чтобы остановка туннеля не ждала сети.
/// Пока вход идёт, вызывает `idle`. `None` — туннель остановили.
fn connect(
    shared: &Shared,
    store: &Store,
    mut idle: impl FnMut(),
) -> Result<Option<SshClient>, End> {
    let (sender, answer) = channel();
    let abandoned = Arc::new(AtomicBool::new(false));
    let (store, server_id, token) = (
        store.clone(),
        shared.config.server_id.clone(),
        abandoned.clone(),
    );
    thread::spawn(move || {
        let result = store.get_server(&server_id).and_then(|profile| {
            SshClient::connect_with_cancellation(&profile, Some(&token), &store)
        });
        // Если ответа уже не ждут, соединение закрывается вместе со значением.
        let _ = sender.send(result);
    });
    while shared.is_wanted() {
        match answer.recv_timeout(ACCEPT_PAUSE) {
            Ok(Ok(client)) => return Ok(Some(client)),
            Ok(Err(error)) => return Err(End::question_or_failure(error)),
            Err(RecvTimeoutError::Timeout) => idle(),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(TunnelFailure::new(TunnelReason::Other).into())
            }
        }
    }
    abandoned.store(true, Ordering::SeqCst);
    Ok(None)
}

/// Имеет ли смысл пробовать ещё раз без пользователя. Отклонённый вход не
/// повторяется: новые sshd после неудачных попыток закрывают адрес на время, а
/// агент каждый раз просил бы подтверждение.
fn may_retry(failure: &TunnelFailure) -> bool {
    match &failure.connection {
        Some(connection) => !connection.step.needs_user(),
        None => failure.reason != TunnelReason::NeedsUser,
    }
}

/// Восстановление связи: паузы растут, пока связь не продержится.
#[derive(Default)]
struct Reconnection {
    failures: usize,
    connected_at: Option<Instant>,
}

impl Reconnection {
    /// Связь есть.
    fn connected(&mut self) {
        self.connected_at = Some(Instant::now());
    }

    /// Пробует войти снова, пока не выйдет или туннель не остановят (`None`).
    /// Пока ждёт, вызывает `idle`. Отказ, который без пользователя не
    /// исправить, останавливает туннель.
    fn wait(
        &mut self,
        shared: &Shared,
        store: &Store,
        mut failure: TunnelFailure,
        mut idle: impl FnMut(),
    ) -> Result<Option<SshClient>, End> {
        if self
            .connected_at
            .take()
            .is_some_and(|since| since.elapsed() >= STEADY_AFTER)
        {
            self.failures = 0;
        }
        loop {
            let pause = RETRY_PAUSES[self.failures.min(RETRY_PAUSES.len() - 1)];
            self.failures += 1;
            shared.change(|progress| {
                progress.phase = Phase::Reconnecting {
                    failure: failure.clone(),
                    retry_at: now() + pause.as_millis() as i64,
                };
            });
            let until = Instant::now() + pause;
            while Instant::now() < until {
                if !shared.is_wanted() {
                    return Ok(None);
                }
                idle();
                thread::sleep(ACCEPT_PAUSE);
            }
            match connect(shared, store, &mut idle) {
                Err(End::Failed(next)) if may_retry(&next) => failure = next,
                // Спросить пользователя из фонового потока некому.
                Err(End::Question(question)) => {
                    return Err(TunnelFailure::from_connection(&question).into())
                }
                answer => return answer,
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod live_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Отключение от сервера не срывается и не ждёт каждый зависший туннель.
    #[test]
    fn hung_tunnels_do_not_hold_a_disconnect() {
        let server_id = uuid::Uuid::new_v4().to_string();
        let hung: Vec<_> = (0..3)
            .map(|_| {
                let shared = Arc::new(Shared::new(TunnelConfig {
                    id: uuid::Uuid::new_v4().to_string(),
                    server_id: server_id.clone(),
                    name: "hung".to_string(),
                    kind: TunnelKind::Remote,
                    bind_host: "localhost".to_string(),
                    bind_port: 8080,
                    target_host: "localhost".to_string(),
                    target_port: 3000,
                }));
                lock(tunnels()).insert(shared.config.id.clone(), shared.clone());
                shared
            })
            .collect();
        let since = Instant::now();
        stop_where(Duration::from_millis(100), |config| {
            config.server_id == server_id
        });
        assert!(since.elapsed() < Duration::from_millis(280));
        for shared in hung {
            assert!(!shared.is_wanted());
            lock(tunnels()).remove(&shared.config.id);
        }
    }
}
