//! Терминалы: у каждого своё соединение и свой поток, пока он открыт.
//!
//! Модуль не знает о Tauri: вывод и конец терминала уходят в переданную
//! функцию. Чтение и ввод ведёт `terminal/session.rs`, а что в терминале
//! работает, узнаёт `terminal/job.rs`.

mod job;
#[cfg(test)]
mod live_tests;
mod session;

use crate::crash::{survive, CRASHED};
use crate::long_session::SessionEnd;
use crate::ssh::{begin_operation, finish_operation, SshClient, KEEPALIVE_INTERVAL_SECONDS};
use crate::storage::Store;
use crate::terminal_failure::{TerminalFailure, TerminalReason};
use crate::AppError;
use serde::{Deserialize, Serialize};
pub(crate) use session::TerminalSignal;
use session::{Order, Wire};
use ssh2::{Channel, ExtendedData};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;
use uuid::Uuid;

/// Просьба открыть терминал.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalRequest {
    pub session_id: String,
    pub server_id: String,
    pub cols: u32,
    pub rows: u32,
    /// Команда вместо оболочки.
    pub command: Option<String>,
}

/// Терминал открыт.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalStarted {
    pub session_id: String,
    pub server_id: String,
}

/// Новый размер экрана терминала, знакомест.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalResize {
    pub session_id: String,
    pub cols: u32,
    pub rows: u32,
}

/// Вывод терминала. `size` интерфейс возвращает, когда показал его.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOutput {
    pub session_id: String,
    pub data: String,
    pub size: usize,
}

/// Событие о конце терминала.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalClosed {
    pub session_id: String,
    pub end: SessionEnd,
}

/// Что сейчас работает в терминале.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum TerminalJob {
    /// Ждёт только оболочка: закрытие ничего не оборвёт.
    Idle,
    /// Работает программа; имени нет, если сервер его не назвал.
    Running { name: Option<String> },
    /// Узнать не удалось.
    Unknown,
}

/// Сколько ввода может ждать программу, которая его не читает.
const MAX_PENDING_INPUT_BYTES: usize = 1024 * 1024;
/// Сколько ждать ответа о том, что работает в терминале. Поток терминала мог
/// застрять на мёртвой связи, поэтому срок держит и тот, кто спрашивает.
const JOB_PATIENCE: Duration = Duration::from_secs(2);

/// Открытый терминал.
#[derive(Clone)]
pub struct TerminalSession {
    server_id: String,
    sender: mpsc::Sender<Order>,
    /// Принятый, но ещё не отправленный ввод, байт.
    pending_input: Arc<AtomicUsize>,
    /// Отправленный интерфейсу, но ещё не показанный вывод, байт.
    unseen: Arc<AtomicUsize>,
    /// Вместо оболочки работает команда: пока терминал открыт, она не закончилась.
    runs_command: bool,
}

/// Открытые терминалы по идентификатору, который выбрал интерфейс.
pub type TerminalSessions = Arc<Mutex<HashMap<String, TerminalSession>>>;

/// Терминал с этим идентификатором. Отказ — он уже закончился.
fn find(sessions: &TerminalSessions, session_id: &str) -> Result<TerminalSession, AppError> {
    sessions
        .lock()
        .map_err(|_| "Terminal session lock was poisoned".to_string())?
        .get(session_id)
        .cloned()
        .ok_or_else(|| TerminalFailure::new(TerminalReason::Gone, "").into())
}

/// Просит у сервера терминал и запускает в нём оболочку или команду.
fn open_channel(client: &mut SshClient, request: &TerminalRequest) -> Result<Channel, AppError> {
    let refused = |error: AppError| {
        AppError::from(TerminalFailure::new(
            TerminalReason::Refused,
            &error.to_string(),
        ))
    };
    let failed = |error: ssh2::Error| {
        AppError::from(TerminalFailure::new(
            TerminalReason::NotStarted,
            error.message(),
        ))
    };
    let mut channel = client.open_channel().map_err(refused)?;
    SshClient::request_pty(&mut channel, request.cols.max(20), request.rows.max(5))
        .map_err(refused)?;
    match command_of(request) {
        Some(command) => channel.exec(command).map_err(failed)?,
        None => channel.shell().map_err(failed)?,
    }
    channel
        .handle_extended_data(ExtendedData::Merge)
        .map_err(failed)?;
    Ok(channel)
}

/// Команда вместо оболочки, если она названа.
fn command_of(request: &TerminalRequest) -> Option<&str> {
    request
        .command
        .as_deref()
        .filter(|command| !command.trim().is_empty())
}

/// Открывает терминал. `emit` вызывается из потока терминала с каждой порцией
/// вывода и один раз с его концом.
pub fn start(
    store: &Store,
    sessions: &TerminalSessions,
    request: &TerminalRequest,
    operation_id: Option<&str>,
    emit: impl Fn(TerminalSignal) + Send + 'static,
) -> Result<TerminalStarted, AppError> {
    let operation = begin_operation(operation_id);
    let cancellation = operation.as_ref().map(|operation| operation.cancellation());
    let started = open(store, sessions, request, cancellation.as_ref(), emit);
    finish_operation(operation);
    started
}

/// То же без учёта операции: её нужно закончить при любом исходе.
fn open(
    store: &Store,
    sessions: &TerminalSessions,
    request: &TerminalRequest,
    cancellation: Option<&Arc<AtomicBool>>,
    emit: impl Fn(TerminalSignal) + Send + 'static,
) -> Result<TerminalStarted, AppError> {
    let session_id = Uuid::parse_str(&request.session_id)
        .map_err(|_| "Invalid terminal session identifier".to_string())?
        .to_string();
    let profile = store.get_server(&request.server_id)?;
    let mut client = SshClient::connect_with_cancellation(&profile, cancellation, store)?;
    let channel = open_channel(&mut client, request)?;
    client
        .session_mut()
        .set_keepalive(true, KEEPALIVE_INTERVAL_SECONDS);
    client.set_nonblocking()?;
    if cancellation.is_some_and(|token| token.load(Ordering::SeqCst)) {
        return Err(AppError::CANCELLED);
    }
    let (sender, receiver) = mpsc::channel();
    let session = TerminalSession {
        server_id: request.server_id.clone(),
        sender,
        pending_input: Arc::default(),
        unseen: Arc::default(),
        runs_command: command_of(request).is_some(),
    };
    sessions
        .lock()
        .map_err(|_| "Terminal session lock was poisoned".to_string())?
        .insert(session_id.clone(), session.clone());
    let wire = Wire::new(
        client,
        channel,
        receiver,
        session.pending_input,
        session.unseen,
    );
    let (id, sessions) = (session_id.clone(), sessions.clone());
    thread::spawn(move || {
        let end = survive(|| wire.run(&emit)).unwrap_or_else(|| SessionEnd::Lost {
            detail: CRASHED.to_string(),
        });
        if let Ok(mut sessions) = sessions.lock() {
            sessions.remove(&id);
        }
        emit(TerminalSignal::Ended(end));
    });
    Ok(TerminalStarted {
        session_id,
        server_id: profile.id,
    })
}

/// Отправляет ввод программе.
pub fn input(sessions: &TerminalSessions, session_id: &str, data: String) -> Result<(), AppError> {
    let session = find(sessions, session_id)?;
    let data = data.into_bytes();
    let length = data.len();
    reserve_input(&session.pending_input, length)
        .map_err(|()| AppError::from(TerminalFailure::new(TerminalReason::InputFull, "")))?;
    session.sender.send(Order::Input(data)).map_err(|_| {
        session.pending_input.fetch_sub(length, Ordering::Relaxed);
        TerminalFailure::new(TerminalReason::Gone, "").into()
    })
}

/// Сообщает программе новый размер экрана.
pub fn resize(sessions: &TerminalSessions, request: &TerminalResize) -> Result<(), AppError> {
    find(sessions, &request.session_id)?
        .sender
        .send(Order::Resize(request.cols, request.rows))
        .map_err(|_| TerminalFailure::new(TerminalReason::Gone, "").into())
}

/// Интерфейс показал столько байт вывода: можно читать дальше. О закрытом
/// терминале сообщать уже некому, и это не ошибка.
pub fn seen(sessions: &TerminalSessions, session_id: &str, size: usize) {
    if let Ok(session) = find(sessions, session_id) {
        // Больше отправленного показать нельзя.
        let _ = change(&session.unseen, |unseen| Some(unseen.saturating_sub(size)));
    }
}

/// Что работает в терминале. Законченный терминал свободен; без ответа за две
/// секунды — неизвестно.
pub fn job(sessions: &TerminalSessions, session_id: &str) -> TerminalJob {
    let Ok(session) = find(sessions, session_id) else {
        return TerminalJob::Idle;
    };
    if session.runs_command {
        return TerminalJob::Running { name: None };
    }
    let (answer, answered) = mpsc::channel();
    if session.sender.send(Order::Job(answer)).is_err() {
        return TerminalJob::Idle;
    }
    answered
        .recv_timeout(JOB_PATIENCE)
        .unwrap_or(TerminalJob::Unknown)
}

/// Просит закрыть терминалы, подходящие под условие.
fn close_where(sessions: &TerminalSessions, wanted: impl Fn(&str, &TerminalSession) -> bool) {
    let Ok(sessions) = sessions.lock() else {
        return;
    };
    for (_, session) in sessions.iter().filter(|(id, session)| wanted(id, session)) {
        let _ = session.sender.send(Order::Close);
    }
}

/// Закрывает терминал. Уже закрытый не считается ошибкой.
pub fn close(sessions: &TerminalSessions, session_id: &str) {
    close_where(sessions, |id, _| id == session_id);
}

/// Закрывает терминалы одного сервера.
pub fn close_server(sessions: &TerminalSessions, server_id: &str) {
    close_where(sessions, |_, session| session.server_id == server_id);
}

/// Занимает место в очереди ввода; ошибка — места нет.
fn reserve_input(pending: &AtomicUsize, length: usize) -> Result<(), ()> {
    change(pending, |current| {
        current
            .checked_add(length)
            .filter(|next| *next <= MAX_PENDING_INPUT_BYTES)
    })
}

/// Меняет счётчик, который одновременно меняют другие потоки; ошибка — новое
/// значение недопустимо, и счётчик прежний. Готовый метод стандартной библиотеки
/// переименован, а нового имени нет в самой старой поддерживаемой версии Rust.
fn change(counter: &AtomicUsize, next: impl Fn(usize) -> Option<usize>) -> Result<(), ()> {
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        let wanted = next(current).ok_or(())?;
        match counter.compare_exchange_weak(current, wanted, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(()),
            Err(changed) => current = changed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Изменения счётчика из разных потоков не теряются.
    #[test]
    fn a_shared_counter_loses_no_change() {
        let counter = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..10_000 {
                        assert_eq!(change(&counter, |value| Some(value + 1)), Ok(()));
                    }
                });
            }
        });
        assert_eq!(counter.load(Ordering::Relaxed), 40_000);
    }

    /// Очередь ввода ограничена и после отказа не меняется.
    #[test]
    fn the_input_queue_is_bounded() {
        let pending = AtomicUsize::new(0);
        assert_eq!(reserve_input(&pending, MAX_PENDING_INPUT_BYTES), Ok(()));
        assert_eq!(reserve_input(&pending, 1), Err(()));
        assert_eq!(pending.load(Ordering::Relaxed), MAX_PENDING_INPUT_BYTES);
        assert_eq!(reserve_input(&pending, usize::MAX), Err(()));
    }

    /// Закрытый терминал свободен, а ввод в него — отказ с причиной.
    #[test]
    fn a_terminal_that_is_gone_is_told() {
        let sessions = TerminalSessions::default();
        assert_eq!(job(&sessions, "x"), TerminalJob::Idle);
        let error = input(&sessions, "x", "ls".to_string()).unwrap_err();
        assert_eq!(
            TerminalFailure::of(&error).unwrap().reason,
            TerminalReason::Gone
        );
        seen(&sessions, "x", 5);
        close(&sessions, "x");
    }
}
