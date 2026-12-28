//! Общее для долгих сеансов, терминала и живых журналов: их учёт, чтение без
//! ожидания и проверка, что сервер ещё отвечает.
//!
//! Сеансу SSH, который молчит, потеря связи не видна: запись уходит в буфер
//! системы и минутами не считается ошибкой. Поэтому после тишины серверу
//! задаётся вопрос, на который он обязан ответить.

use crate::crash::{survive, CRASHED};
use crate::ssh::exchange::SSH_WOULD_BLOCK;
use crate::AppError;
use serde::Serialize;
use ssh2::{Channel, ErrorCode};
use std::collections::hash_map::{Entry, HashMap};
use std::io::{ErrorKind, Read};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Чем закончился долгий сеанс: терминал или слежение за журналом.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SessionEnd {
    /// Оболочка или команда закончилась; без кода, если он не пришёл или
    /// программу убил сигнал.
    Exited { status: Option<i32> },
    /// Связь потеряна: что стало с программой, неизвестно.
    Lost { detail: String },
    /// Закрыт приложением.
    Closed,
}

impl SessionEnd {
    /// Конец из-за потери связи или ошибки приложения; `detail` её объясняет.
    pub(crate) fn lost(detail: impl ToString) -> Self {
        Self::Lost {
            detail: detail.to_string(),
        }
    }
}

/// То, через что приложение управляет открытым сеансом: сам он живёт в своём
/// потоке.
pub(crate) trait Control: Clone + Send + 'static {
    /// Просит сеанс закончиться. Тот, что уже закончился, не слушает, и это не
    /// ошибка.
    fn close(&self);
}

/// Сеанс на учёте.
struct Listed<C> {
    server_id: String,
    control: C,
}

/// Открытые сеансы одного вида по идентификаторам, которые выбрал интерфейс.
/// Копии ведут к одному списку.
#[derive(Clone)]
pub(crate) struct OpenSessions<C>(Arc<Mutex<HashMap<String, Listed<C>>>>);

impl<C> Default for OpenSessions<C> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<C: Control> OpenSessions<C> {
    /// Список под замком. Паника, случившаяся под ним, список не портит.
    fn list(&self) -> MutexGuard<'_, HashMap<String, Listed<C>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Управление сеансом; `None` — он закончился или его не было.
    pub(crate) fn find(&self, id: &str) -> Option<C> {
        self.list().get(id).map(|listed| listed.control.clone())
    }

    /// Просит закончиться один сеанс.
    pub(crate) fn close(&self, id: &str) {
        if let Some(control) = self.find(id) {
            control.close();
        }
    }

    /// Просит закончиться все сеансы сервера.
    pub(crate) fn close_server(&self, server_id: &str) {
        for listed in self.list().values() {
            if listed.server_id == server_id {
                listed.control.close();
            }
        }
    }

    /// Ставит сеанс на учёт и ведёт его в своём потоке, пока `work` не вернёт
    /// конец. О конце `emit` узнаёт последним, один раз, и сеанса на учёте уже
    /// нет; паника внутри `work` — тоже конец. Ошибка — такой идентификатор
    /// занят, и ничего не началось.
    pub(crate) fn run<S: From<SessionEnd> + 'static>(
        &self,
        id: &str,
        server_id: &str,
        control: C,
        emit: impl Fn(S) + Send + 'static,
        work: impl FnOnce(&dyn Fn(S)) -> SessionEnd + Send + 'static,
    ) -> Result<(), AppError> {
        match self.list().entry(id.to_string()) {
            Entry::Occupied(_) => return Err(format!("The session {id} is already open").into()),
            Entry::Vacant(place) => place.insert(Listed {
                server_id: server_id.to_string(),
                control,
            }),
        };
        let (id, sessions) = (id.to_string(), self.clone());
        thread::spawn(move || {
            let end = survive(|| work(&emit)).unwrap_or_else(|| SessionEnd::lost(CRASHED));
            sessions.list().remove(&id);
            emit(end.into());
        });
        Ok(())
    }
}

/// Пауза, когда делать нечего.
pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(12);
/// После такой тишины серверу задаётся вопрос.
const QUIET_LIMIT: Duration = Duration::from_secs(15);
/// Сколько ждать ответа на него.
const ANSWER_LIMIT: Duration = Duration::from_secs(15);
/// Сколько ждать кода выхода после конца вывода.
const EXIT_PATIENCE: Duration = Duration::from_secs(1);

/// Срок ответа libssh2 вышел (`LIBSSH2_ERROR_TIMEOUT`).
const SSH_TIMED_OUT: ErrorCode = ErrorCode::Session(-9);

/// Просит ли libssh2 повторить вызов: данных ещё нет или отправка не закончена.
pub(crate) fn asks_to_wait(error: &ssh2::Error) -> bool {
    [SSH_WOULD_BLOCK, SSH_TIMED_OUT].contains(&error.code())
}

/// То же для чтения и записи.
pub(crate) fn io_asks_to_wait(error: &std::io::Error) -> bool {
    use ErrorKind::{Interrupted, TimedOut, WouldBlock};
    [WouldBlock, Interrupted, TimedOut].contains(&error.kind())
}

/// Дописывает в `output` всё, что уже пришло, но не больше `limit` байт за вызов.
/// Возвращает, пришло ли что-нибудь.
pub(crate) fn read_ready(
    channel: &mut Channel,
    output: &mut Vec<u8>,
    limit: usize,
) -> std::io::Result<bool> {
    let mut buffer = [0_u8; 16 * 1024];
    let before = output.len();
    while output.len() - before < limit {
        match channel.read(&mut buffer) {
            Ok(0) => break,
            Ok(size) => output.extend_from_slice(&buffer[..size]),
            Err(error) if io_asks_to_wait(&error) => break,
            Err(error) => return Err(error),
        }
    }
    Ok(output.len() > before)
}

/// Чем закончилась программа, вывод которой прочитан. Код приходит отдельно от
/// конца вывода; не пришёл или программу убил сигнал — кода нет.
pub(crate) fn exit_of(channel: &mut Channel) -> SessionEnd {
    let since = Instant::now();
    let closed = loop {
        match channel.wait_close() {
            Ok(()) => break true,
            Err(error) if asks_to_wait(&error) && since.elapsed() < EXIT_PATIENCE => {
                thread::sleep(POLL_INTERVAL);
            }
            Err(_) => break false,
        }
    };
    let killed = channel
        .exit_signal()
        .is_ok_and(|status| status.exit_signal.is_some());
    let status = (closed && !killed)
        .then(|| channel.exit_status().ok())
        .flatten();
    SessionEnd::Exited { status }
}

/// Отвечает ли сервер.
pub(crate) struct Liveness {
    heard_at: Instant,
    asked_at: Option<Instant>,
}

impl Liveness {
    /// Сеанс только что открыт: сервер отвечал.
    pub(crate) fn new() -> Self {
        Self {
            heard_at: Instant::now(),
            asked_at: None,
        }
    }

    /// От сервера что-то пришло.
    pub(crate) fn heard(&mut self) {
        self.heard_at = Instant::now();
    }

    /// Ждёт ли вопрос ответа: пока он не дошёл, другие запросы этого канала
    /// начинать нельзя.
    pub(crate) fn is_asking(&self) -> bool {
        self.asked_at.is_some()
    }

    /// Задаёт вопрос после тишины и принимает ответ. Ошибка — связь потеряна.
    ///
    /// Вопрос — переменная окружения для канала, в котором программа уже
    /// запущена: менять что-либо поздно, и сервер отказывает. Отказ — тоже
    /// ответ. Другого запроса с ответом, который ничего не меняет и не занимает
    /// ещё один канал, libssh2 не умеет.
    pub(crate) fn check(&mut self, channel: &mut Channel) -> Result<(), AppError> {
        let asked_at = match self.asked_at {
            Some(asked_at) => asked_at,
            None if self.heard_at.elapsed() < QUIET_LIMIT => return Ok(()),
            None => *self.asked_at.insert(Instant::now()),
        };
        match channel.setenv("SERVMGRBOX_CHECK", "1") {
            Err(error) if asks_to_wait(&error) => {
                if asked_at.elapsed() < ANSWER_LIMIT {
                    return Ok(());
                }
                Err("The server stopped answering".into())
            }
            // Канал отказал в переменной: сервер на месте.
            Ok(()) => {
                self.answered();
                Ok(())
            }
            Err(error) if error.code() == ErrorCode::Session(-22) => {
                self.answered();
                Ok(())
            }
            Err(error) => Err(error.message().to_string().into()),
        }
    }

    /// Ответ получен.
    fn answered(&mut self) {
        self.asked_at = None;
        self.heard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Сеанс теста: заканчивается по просьбе.
    #[derive(Clone)]
    struct Bell(mpsc::Sender<()>);

    impl Control for Bell {
        fn close(&self) {
            let _ = self.0.send(());
        }
    }

    /// Открывает сеанс, который ждёт просьбы закончиться, и отдаёт его сообщения.
    fn open(
        sessions: &OpenSessions<Bell>,
        id: &str,
        server_id: &str,
    ) -> Result<mpsc::Receiver<SessionEnd>, AppError> {
        let (bell, rung) = mpsc::channel();
        let (sender, ends) = mpsc::channel();
        let left = sessions.clone();
        let own = id.to_string();
        sessions.run(
            id,
            server_id,
            Bell(bell),
            move |end: SessionEnd| {
                // О конце сообщают, когда сеанса на учёте уже нет.
                assert!(left.find(&own).is_none());
                sender.send(end).unwrap();
            },
            move |_| {
                rung.recv().unwrap();
                SessionEnd::Closed
            },
        )?;
        Ok(ends)
    }

    /// Конец сеанса или ничего, если он ещё идёт.
    fn end(ends: &mpsc::Receiver<SessionEnd>) -> Option<SessionEnd> {
        ends.recv_timeout(Duration::from_millis(300)).ok()
    }

    /// Просьба касается только своего сеанса и своего сервера.
    #[test]
    fn only_the_named_sessions_are_closed() {
        let sessions = OpenSessions::default();
        let first = open(&sessions, "1", "a").unwrap();
        let second = open(&sessions, "2", "a").unwrap();
        let other = open(&sessions, "3", "b").unwrap();
        sessions.close("1");
        sessions.close("missing");
        assert_eq!(end(&first), Some(SessionEnd::Closed));
        assert_eq!(end(&second), None);
        sessions.close_server("a");
        assert_eq!(end(&second), Some(SessionEnd::Closed));
        assert_eq!(end(&other), None);
        assert!(sessions.find("3").is_some());
        sessions.close_server("b");
        assert_eq!(end(&other), Some(SessionEnd::Closed));
        assert!(sessions.list().is_empty());
    }

    /// Занятый идентификатор — отказ, а идущий сеанс остаётся на учёте. После
    /// конца идентификатор снова свободен.
    #[test]
    fn an_open_session_keeps_its_id() {
        let sessions = OpenSessions::default();
        let first = open(&sessions, "1", "a").unwrap();
        assert!(open(&sessions, "1", "a").is_err());
        sessions.close("1");
        assert_eq!(end(&first), Some(SessionEnd::Closed));
        assert!(open(&sessions, "1", "a").is_ok());
        sessions.close("1");
    }

    /// Паника внутри сеанса — его конец, а не вечное ожидание.
    #[test]
    fn a_panic_ends_the_session() {
        let sessions = OpenSessions::default();
        let (bell, _) = mpsc::channel();
        let (sender, ends) = mpsc::channel();
        sessions
            .run(
                "1",
                "a",
                Bell(bell),
                move |end: SessionEnd| sender.send(end).unwrap(),
                |_| panic!("a test panic"),
            )
            .unwrap();
        assert_eq!(end(&ends), Some(SessionEnd::lost(CRASHED)));
        assert!(sessions.find("1").is_none());
    }
}
