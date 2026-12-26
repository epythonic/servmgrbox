//! Поток одного терминала: ввод, вывод, размер, проверка связи и конец.

use super::job;
use crate::long_session::{asks_to_wait, io_asks_to_wait, read_ready, Liveness, POLL_INTERVAL};
use crate::models::{TerminalEnd, TerminalJob};
use crate::ssh::{sanitize_remote_message, SshClient};
use crate::utf8_stream::{take_rest, take_text};
use ssh2::Channel;
use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

/// Сколько вывода может ждать показа. Дальше канал не читается, окно SSH
/// заполняется, и программа на сервере ждёт сама.
const UNSEEN_LIMIT: usize = 512 * 1024;
/// Сколько байт отправлять интерфейсу за раз.
const PORTION: usize = 64 * 1024;
/// Сколько ждать кода выхода после конца вывода.
const EXIT_PATIENCE: Duration = Duration::from_secs(1);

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
    Ended(TerminalEnd),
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
    /// Прошлая запись не закончена: libssh2 требует повторить именно её и не
    /// начинать другую.
    writing: bool,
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
            writing: false,
            liveness: Liveness::new(),
        }
    }

    /// Работает до конца терминала и называет его. Возвращается, когда всё, что
    /// напечатано, уже отправлено.
    pub(super) fn run(mut self, emit: &dyn Fn(TerminalSignal)) -> TerminalEnd {
        let mut bytes = Vec::new();
        let end = loop {
            if self.take_orders() {
                break TerminalEnd::Closed;
            }
            let moved = match self.step(&mut bytes) {
                Ok(moved) => moved,
                Err(detail) => {
                    break TerminalEnd::Lost {
                        detail: sanitize_remote_message(&detail),
                    }
                }
            };
            self.show(take_text(&mut bytes), emit);
            if !moved {
                // Конец вывода виден, только когда прочитано всё.
                if self.channel.eof() {
                    break self.exit();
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
    fn step(&mut self, bytes: &mut Vec<u8>) -> Result<bool, String> {
        let mut moved = false;
        // Пока запись или вопрос не закончены, другой запрос начинать нельзя.
        if !self.writing && !self.liveness.is_asking() {
            self.resize()?;
            for answer in std::mem::take(&mut self.questions) {
                // Спросивший мог не дождаться.
                let _ = answer.send(job::read(&mut self.client));
            }
        }
        if !self.liveness.is_asking() {
            moved |= self.write()?;
        }
        if self.unseen.load(Ordering::Relaxed) < UNSEEN_LIMIT {
            let read =
                read_ready(&mut self.channel, bytes, PORTION).map_err(|error| error.to_string())?;
            if read {
                self.liveness.heard();
            }
            moved |= read;
        }
        if !self.writing {
            self.liveness.check(&mut self.channel)?;
        }
        Ok(moved)
    }

    /// Сообщает серверу последний размер экрана.
    fn resize(&mut self) -> Result<(), String> {
        let Some((cols, rows)) = self.size else {
            return Ok(());
        };
        match self.channel.request_pty_size(cols, rows, None, None) {
            Ok(()) => self.size = None,
            Err(error) if asks_to_wait(&error) => {}
            Err(error) => return Err(error.message().to_string()),
        }
        Ok(())
    }

    /// Отправляет следующую часть ввода.
    fn write(&mut self) -> Result<bool, String> {
        let Some((data, sent)) = self.input.front_mut() else {
            return Ok(false);
        };
        match self.channel.write(&data[*sent..]) {
            Ok(0) => self.writing = true,
            Err(error) if io_asks_to_wait(&error) => self.writing = true,
            Err(error) => return Err(error.to_string()),
            Ok(size) => {
                self.writing = false;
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

    /// Код, с которым программа закончилась. Он приходит отдельно от конца
    /// вывода; не пришёл или программу убил сигнал — кода нет.
    fn exit(&mut self) -> TerminalEnd {
        let since = Instant::now();
        let closed = loop {
            match self.channel.wait_close() {
                Ok(()) => break true,
                Err(error) if asks_to_wait(&error) && since.elapsed() < EXIT_PATIENCE => {
                    thread::sleep(POLL_INTERVAL);
                }
                Err(_) => break false,
            }
        };
        let killed = self
            .channel
            .exit_signal()
            .is_ok_and(|status| status.exit_signal.is_some());
        let status = (closed && !killed)
            .then(|| self.channel.exit_status().ok())
            .flatten();
        TerminalEnd::Exited { status }
    }
}
