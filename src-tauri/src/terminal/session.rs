//! Поток одного терминала: ввод, вывод, размер, проверка связи и конец.

use super::job;
use crate::long_session::SessionEnd;
use crate::long_session::{
    asks_to_wait, exit_of, io_asks_to_wait, read_ready, Liveness, POLL_INTERVAL,
};
use crate::ssh::SshClient;
use crate::terminal::TerminalJob;
use crate::utf8_stream::{take_rest, take_text};
use crate::AppError;
use ssh2::Channel;
use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

/// Сколько вывода может ждать показа. Дальше канал не читается, окно SSH
/// заполняется, и программа на сервере ждёт сама.
const UNSEEN_LIMIT: usize = 512 * 1024;
/// Сколько байт отправлять интерфейсу за раз.
const PORTION: usize = 64 * 1024;

/// Просьба к потоку терминала.
pub(super) enum Order {
    Input(Vec<u8>),
    Resize(u32, u32),
    /// Сказать, что сейчас работает.
    Job(mpsc::Sender<TerminalJob>),
    Close,
}

/// Что терминал сообщает интерфейсу.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TerminalSignal {
    /// Вывод и его размер в байтах: столько же интерфейс подтвердит.
    Output {
        data: String,
        size: usize,
    },
    Ended(SessionEnd),
}

/// Отправка, которую libssh2 не закончил. Он требует повторить именно её: любой
/// другой запрос он тоже попросит подождать, и терминал встал бы навсегда.
#[derive(Clone, Copy)]
enum Unfinished {
    /// Сообщение об этом размере экрана.
    Resize(u32, u32),
    /// Порция ввода.
    Write,
}

/// Соединение одного терминала и всё, что ждёт отправки.
pub(super) struct Wire {
    client: SshClient,
    channel: Channel,
    orders: mpsc::Receiver<Order>,
    /// Принятый ввод; число — сколько из порции уже отправлено.
    input: VecDeque<(Vec<u8>, usize)>,
    pending_input: Arc<AtomicUsize>,
    unseen: Arc<AtomicUsize>,
    size: Option<(u32, u32)>,
    questions: Vec<mpsc::Sender<TerminalJob>>,
    unfinished: Option<Unfinished>,
    liveness: Liveness,
}

impl Wire {
    /// Готовит поток к работе; соединение уже не ждёт (`set_nonblocking`).
    pub(super) fn new(
        client: SshClient,
        channel: Channel,
        orders: mpsc::Receiver<Order>,
        pending_input: Arc<AtomicUsize>,
        unseen: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            client,
            channel,
            orders,
            input: VecDeque::new(),
            pending_input,
            unseen,
            size: None,
            questions: Vec::new(),
            unfinished: None,
            liveness: Liveness::new(),
        }
    }

    /// Работает до конца терминала и называет его. Возвращается, когда всё, что
    /// напечатано, уже отправлено.
    pub(super) fn run(mut self, emit: &dyn Fn(TerminalSignal)) -> SessionEnd {
        let mut bytes = Vec::new();
        let end = loop {
            if self.take_orders() {
                break SessionEnd::Closed;
            }
            let moved = match self.step(&mut bytes) {
                Ok(moved) => moved,
                Err(detail) => {
                    break SessionEnd::Lost {
                        detail: detail.to_string(),
                    }
                }
            };
            self.show(take_text(&mut bytes), emit);
            if !moved {
                // Конец вывода виден, только когда прочитано всё.
                if self.channel.eof() {
                    break exit_of(&mut self.channel);
                }
                thread::sleep(POLL_INTERVAL);
            }
        };
        self.show(take_rest(&mut bytes), emit);
        let _ = self.channel.close();
        end
    }

    /// Отправляет текст интерфейсу; пустой не отправляется.
    fn show(&self, data: String, emit: &dyn Fn(TerminalSignal)) {
        if data.is_empty() {
            return;
        }
        let size = data.len();
        self.unseen.fetch_add(size, Ordering::Relaxed);
        emit(TerminalSignal::Output { data, size });
    }

    /// Забирает просьбы. Возвращает, просят ли закрыть терминал.
    fn take_orders(&mut self) -> bool {
        loop {
            match self.orders.try_recv() {
                Ok(Order::Input(data)) if data.is_empty() => {}
                Ok(Order::Input(data)) => self.input.push_back((data, 0)),
                Ok(Order::Resize(cols, rows)) => self.size = Some((cols.max(20), rows.max(5))),
                Ok(Order::Job(answer)) => self.questions.push(answer),
                Ok(Order::Close) | Err(mpsc::TryRecvError::Disconnected) => return true,
                Err(mpsc::TryRecvError::Empty) => return false,
            }
        }
    }

    /// Один проход: отправить своё, прочитать чужое. Возвращает, было ли что
    /// делать; ошибка — связь потеряна.
    fn step(&mut self, bytes: &mut Vec<u8>) -> Result<bool, AppError> {
        let mut moved = false;
        // Пока отправка или вопрос не закончены, другой запрос начинать нельзя.
        if !self.liveness.is_asking() {
            if !matches!(self.unfinished, Some(Unfinished::Write)) {
                self.resize()?;
            }
            if self.unfinished.is_none() {
                for answer in std::mem::take(&mut self.questions) {
                    // Спросивший мог не дождаться.
                    let _ = answer.send(job::read(&mut self.client));
                }
            }
            if !matches!(self.unfinished, Some(Unfinished::Resize(..))) {
                moved |= self.write()?;
            }
        }
        if self.unseen.load(Ordering::Relaxed) < UNSEEN_LIMIT {
            let read =
                read_ready(&mut self.channel, bytes, PORTION).map_err(|error| error.to_string())?;
            if read {
                self.liveness.heard();
            }
            moved |= read;
        }
        if self.unfinished.is_none() {
            self.liveness.check(&mut self.channel)?;
        }
        Ok(moved)
    }

    /// Сообщает серверу последний размер экрана. Незаконченное сообщение сначала
    /// дошлёт, а размер, который пришёл за это время, уйдёт следующим.
    fn resize(&mut self) -> Result<(), AppError> {
        let (cols, rows) = match (self.unfinished, self.size) {
            (Some(Unfinished::Resize(cols, rows)), _) | (_, Some((cols, rows))) => (cols, rows),
            _ => return Ok(()),
        };
        match self.channel.request_pty_size(cols, rows, None, None) {
            Ok(()) => {
                self.unfinished = None;
                if self.size == Some((cols, rows)) {
                    self.size = None;
                }
            }
            Err(error) if asks_to_wait(&error) => {
                self.unfinished = Some(Unfinished::Resize(cols, rows));
            }
            Err(error) => return Err(error.message().to_string().into()),
        }
        Ok(())
    }

    /// Отправляет следующую часть ввода.
    fn write(&mut self) -> Result<bool, AppError> {
        let Some((data, sent)) = self.input.front_mut() else {
            return Ok(false);
        };
        match self.channel.write(&data[*sent..]) {
            Ok(0) => self.unfinished = Some(Unfinished::Write),
            Err(error) if io_asks_to_wait(&error) => self.unfinished = Some(Unfinished::Write),
            Err(error) => return Err(error.to_string().into()),
            Ok(size) => {
                self.unfinished = None;
                *sent += size;
                self.pending_input.fetch_sub(size, Ordering::Relaxed);
                if *sent == data.len() {
                    self.input.pop_front();
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
}
