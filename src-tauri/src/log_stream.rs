//! Слежение за журналами: у каждого своё соединение и свой поток, пока вкладка
//! открыта.
//!
//! Модуль не знает о Tauri: строки и конец слежения уходят в переданную функцию.
//! Откуда и чьими правами читать, решает `logs.rs`, а команду ведёт
//! `scripts/log_follow.sh`: он завершает её, когда связь закрыта или потеряна.

#[cfg(test)]
mod live_tests;

use crate::crash::{survive, CRASHED};
use crate::log_failure::{LogFailure, LogReason};
use crate::logs;
use crate::logs::{LogOrigin, LogRequest};
use crate::long_session::SessionEnd;
use crate::long_session::{exit_of, read_ready, Liveness, POLL_INTERVAL};
use crate::script_output::{new_mark, over_stdin};
use crate::ssh::{
    begin_operation, ensure_not_cancelled, finish_operation, SshClient, KEEPALIVE_INTERVAL_SECONDS,
};
use crate::storage::Store;
use crate::utf8_stream::{take_rest, take_text};
use crate::AppError;
use serde::{Deserialize, Serialize};
use ssh2::{Channel, ExtendedData};
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use uuid::Uuid;
use zeroize::Zeroizing;

/// Просьба следить за журналом.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogStreamRequest {
    pub session_id: String,
    pub server_id: String,
    pub log: LogRequest,
}

/// Слежение началось.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogStreamStarted {
    pub session_id: String,
    pub origin: LogOrigin,
    /// Показаны только записи пользователя соединения: остальные ему не видны.
    pub partial: bool,
}

/// Новые строки журнала. Следующие придут, когда интерфейс покажет эти.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogOutput {
    pub session_id: String,
    pub text: String,
    /// Сколько строк перед этими отброшено: их было больше предела.
    pub dropped: u64,
}

/// Событие о конце слежения.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogStreamClosed {
    pub session_id: String,
    pub end: SessionEnd,
}

/// Скрипт, который ведёт чтение и завершает его вместе со связью.
const FOLLOW_SCRIPT: &str = include_str!("scripts/log_follow.sh");
/// Как часто отдавать строки интерфейсу.
const EVENT_INTERVAL: Duration = Duration::from_millis(100);
/// Сколько непоказанного хранить. Сверх этого отбрасывается начало: у журнала
/// важнее последние строки, а сервер из-за окна приложения ждать не должен.
const PENDING_LIMIT: usize = 1024 * 1024;
/// Сколько байт читать за один проход.
const PORTION: usize = 256 * 1024;
/// Сколько ждать первого слова скрипта.
const START_PATIENCE: Duration = Duration::from_secs(20);

/// Открытое слежение.
#[derive(Clone)]
pub struct LogSession {
    server_id: String,
    /// Сообщение сюда завершает поток.
    close: mpsc::Sender<()>,
    /// Интерфейс показал прошлую порцию и готов к следующей.
    ready: Arc<AtomicBool>,
}

/// Открытые слежения по идентификатору, который выбрал интерфейс.
pub type LogSessions = Arc<Mutex<HashMap<String, LogSession>>>;

/// Что слежение сообщает интерфейсу.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LogSignal {
    /// Строки и сколько перед ними отброшено.
    Output {
        text: String,
        dropped: u64,
    },
    Ended(SessionEnd),
}

/// Начинает следить за журналом. Ничего на сервере не меняет. `emit` вызывается из
/// потока слежения с каждой порцией строк и один раз с концом; следующая порция
/// ждёт `shown`.
pub fn start(
    store: &Store,
    sessions: &LogSessions,
    request: &LogStreamRequest,
    operation_id: Option<&str>,
    emit: impl Fn(LogSignal) + Send + 'static,
) -> Result<LogStreamStarted, AppError> {
    let operation = begin_operation(operation_id);
    let cancellation = operation.as_ref().map(|operation| operation.cancellation());
    let started = open(store, sessions, request, cancellation.as_ref(), emit);
    finish_operation(operation);
    started
}

/// То же без учёта операции: её нужно закончить при любом исходе.
fn open(
    store: &Store,
    sessions: &LogSessions,
    request: &LogStreamRequest,
    cancellation: Option<&Arc<AtomicBool>>,
    emit: impl Fn(LogSignal) + Send + 'static,
) -> Result<LogStreamStarted, AppError> {
    let session_id = Uuid::parse_str(&request.session_id)
        .map_err(|_| "Invalid log stream identifier".to_string())?
        .to_string();
    let profile = store.get_server(&request.server_id)?;
    let mut client = SshClient::connect_with_cancellation(&profile, cancellation, store)?;
    let reading = logs::prepare(&mut client, &profile, store, &request.log)?;
    let mark = new_mark();
    let (command, input) = over_stdin(FOLLOW_SCRIPT, &reading.command, &mark);
    let (command, input) = match &reading.root {
        Some(root) => {
            let (command, input) = root.wrap(&command, Some(&input));
            (command, input.unwrap_or_default())
        }
        None => (command, Zeroizing::new(input)),
    };
    let mut channel = launch(&mut client, &command, &input)
        .map_err(|error| LogFailure::new(LogReason::NotStarted, &error.to_string()))?;
    client
        .session_mut()
        .set_keepalive(true, KEEPALIVE_INTERVAL_SECONDS);
    client.set_nonblocking()?;
    let bytes = await_start(&mut channel, &mark, cancellation)?;

    let (close, closed) = mpsc::channel();
    let session = LogSession {
        server_id: request.server_id.clone(),
        close,
        ready: Arc::new(AtomicBool::new(true)),
    };
    let ready = session.ready.clone();
    sessions
        .lock()
        .map_err(|_| "Log stream lock was poisoned".to_string())?
        .insert(session_id.clone(), session);
    let (id, sessions) = (session_id.clone(), sessions.clone());
    thread::spawn(move || {
        let end =
            survive(|| follow(&mut channel, &closed, &ready, bytes, &emit)).unwrap_or_else(|| {
                SessionEnd::Lost {
                    detail: CRASHED.to_string(),
                }
            });
        let _ = channel.close();
        // Конец соединения — конец ввода скрипта, даже если канал закрыть не вышло.
        drop(channel);
        drop(client);
        if let Ok(mut sessions) = sessions.lock() {
            sessions.remove(&id);
        }
        emit(LogSignal::Ended(end));
    });
    Ok(LogStreamStarted {
        session_id,
        origin: reading.origin,
        partial: reading.partial,
    })
}

/// Запускает команду; её ввод остаётся открытым.
fn launch(client: &mut SshClient, command: &str, input: &[u8]) -> Result<Channel, AppError> {
    let mut channel = client.open_channel()?;
    channel
        .exec(command)
        .map_err(|error| error.message().to_string())?;
    channel
        .write_all(input)
        .map_err(|error| error.to_string())?;
    channel
        .handle_extended_data(ExtendedData::Merge)
        .map_err(|error| error.message().to_string())?;
    Ok(channel)
}

/// Ждёт строку скрипта о начале и возвращает то, что пришло после неё. Без неё
/// чтение не началось: слова sudo или оболочки входа становятся причиной отказа.
fn await_start(
    channel: &mut Channel,
    mark: &str,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, AppError> {
    let failed = |words: &str| Err(LogFailure::new(LogReason::NotStarted, words).into());
    let since = Instant::now();
    let mut bytes = Vec::new();
    loop {
        ensure_not_cancelled(cancellation)?;
        let read = match read_ready(channel, &mut bytes, PORTION) {
            Ok(read) => read,
            Err(error) => return failed(&error.to_string()),
        };
        if let Some(rest) = after_start(&bytes, mark) {
            return Ok(rest.to_vec());
        }
        if !read {
            if channel.eof() || since.elapsed() >= START_PATIENCE {
                return failed(&take_rest(&mut bytes));
            }
            thread::sleep(POLL_INTERVAL);
        }
    }
}

/// Байты после строки «метка start»; `None`, пока её нет.
fn after_start<'a>(bytes: &'a [u8], mark: &str) -> Option<&'a [u8]> {
    let line = format!("{mark} start\n");
    let at = bytes
        .windows(line.len())
        .position(|window| window == line.as_bytes())?;
    Some(&bytes[at + line.len()..])
}

/// Читает журнал до конца, закрытия или потери связи.
fn follow(
    channel: &mut Channel,
    closed: &mpsc::Receiver<()>,
    ready: &AtomicBool,
    mut bytes: Vec<u8>,
    emit: &dyn Fn(LogSignal),
) -> SessionEnd {
    let mut liveness = Liveness::new();
    let mut dropped = 0;
    let mut told_at: Option<Instant> = None;
    let end = loop {
        if !matches!(closed.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            return SessionEnd::Closed;
        }
        let moved = match read_ready(channel, &mut bytes, PORTION) {
            Ok(moved) => moved,
            Err(error) => break lost(&error.to_string()),
        };
        if moved {
            liveness.heard();
            dropped += cut(&mut bytes, PENDING_LIMIT);
        }
        if told_at.is_none_or(|at| at.elapsed() >= EVENT_INTERVAL) && ready.load(Ordering::Acquire)
        {
            let text = take_text(&mut bytes);
            if !text.is_empty() {
                told_at = Some(Instant::now());
                ready.store(false, Ordering::Release);
                emit(LogSignal::Output {
                    text,
                    dropped: std::mem::take(&mut dropped),
                });
            }
        }
        if !moved {
            // Конец вывода виден, только когда прочитано всё.
            if channel.eof() {
                break exit_of(channel);
            }
            if let Err(error) = liveness.check(channel) {
                break lost(&error.to_string());
            }
            thread::sleep(POLL_INTERVAL);
        }
    };
    let text = take_rest(&mut bytes);
    if !text.is_empty() {
        emit(LogSignal::Output { text, dropped });
    }
    end
}

/// Конец из-за потери связи.
fn lost(detail: &str) -> SessionEnd {
    SessionEnd::Lost {
        detail: detail.to_string(),
    }
}

/// Оставляет последние `limit` байт, начиная с целой строки, и возвращает, сколько
/// строк отброшено. У строки длиннее предела отбрасывается начало.
fn cut(bytes: &mut Vec<u8>, limit: usize) -> u64 {
    let Some(extra) = bytes.len().checked_sub(limit).filter(|extra| *extra > 0) else {
        return 0;
    };
    let end = bytes[extra - 1..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(extra, |at| extra + at);
    let lines = bytes[..end].iter().filter(|byte| **byte == b'\n').count();
    bytes.drain(..end);
    u64::try_from(lines).unwrap_or(u64::MAX).max(1)
}

/// Интерфейс показал прошлую порцию. О закрытом слежении сообщать уже некому, и это
/// не ошибка.
pub fn shown(sessions: &LogSessions, session_id: &str) {
    if let Some(session) = sessions
        .lock()
        .ok()
        .as_ref()
        .and_then(|sessions| sessions.get(session_id))
    {
        session.ready.store(true, Ordering::Release);
    }
}

/// Просит закончить слежения, подходящие под условие.
fn close_where(sessions: &LogSessions, wanted: impl Fn(&str, &LogSession) -> bool) {
    let Ok(sessions) = sessions.lock() else {
        return;
    };
    for (_, session) in sessions.iter().filter(|(id, session)| wanted(id, session)) {
        let _ = session.close.send(());
    }
}

/// Заканчивает слежение. Уже законченное не считается ошибкой.
pub fn close(sessions: &LogSessions, session_id: &str) {
    close_where(sessions, |id, _| id == session_id);
}

/// Заканчивает все слежения одного сервера.
pub fn close_server(sessions: &LogSessions, server_id: &str) {
    close_where(sessions, |_, session| session.server_id == server_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Остаются последние строки целиком, а отброшенные сосчитаны.
    #[test]
    fn the_end_of_a_big_portion_stays() {
        let kept = |text: &str, limit: usize| {
            let mut bytes = text.as_bytes().to_vec();
            let dropped = cut(&mut bytes, limit);
            (String::from_utf8(bytes).unwrap(), dropped)
        };
        assert_eq!(kept("a\nb\nc\n", 6), ("a\nb\nc\n".to_string(), 0));
        assert_eq!(kept("a\nb\nc\n", 5), ("b\nc\n".to_string(), 1));
        assert_eq!(kept("a\nb\nc\n", 4), ("b\nc\n".to_string(), 1));
        assert_eq!(kept("a\nb\nc\n", 3), ("c\n".to_string(), 2));
        assert_eq!(kept("abcdef", 4), ("cdef".to_string(), 1));
    }

    /// Чтение началось только после слова скрипта, что бы ни стояло до него.
    #[test]
    fn the_log_begins_after_the_word_of_the_script() {
        assert_eq!(after_start(b"Welcome\nm1 star", "m1"), None);
        assert_eq!(
            after_start(b"Welcome\nm1 start\nline\n", "m1"),
            Some(&b"line\n"[..])
        );
        assert_eq!(after_start(b"m1 start\n", "m1"), Some(&b""[..]));
    }
}
