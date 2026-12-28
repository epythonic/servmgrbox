//! Общее для долгих сеансов, терминала и живых журналов: чтение без ожидания и
//! проверка, что сервер ещё отвечает.
//!
//! Сеансу SSH, который молчит, потеря связи не видна: запись уходит в буфер
//! системы и минутами не считается ошибкой. Поэтому после тишины серверу
//! задаётся вопрос, на который он обязан ответить.

use crate::AppError;
use serde::Serialize;
use ssh2::{Channel, ErrorCode};
use std::io::{ErrorKind, Read};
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

/// Пауза, когда делать нечего.
pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(12);
/// После такой тишины серверу задаётся вопрос.
const QUIET_LIMIT: Duration = Duration::from_secs(15);
/// Сколько ждать ответа на него.
const ANSWER_LIMIT: Duration = Duration::from_secs(15);
/// Сколько ждать кода выхода после конца вывода.
const EXIT_PATIENCE: Duration = Duration::from_secs(1);

/// Просит ли libssh2 повторить вызов: данных ещё нет или отправка не закончена.
pub(crate) fn asks_to_wait(error: &ssh2::Error) -> bool {
    matches!(
        error.code(),
        ErrorCode::Session(-37) | ErrorCode::Session(-9)
    )
}

/// То же для чтения и записи.
pub(crate) fn io_asks_to_wait(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::TimedOut
    )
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
