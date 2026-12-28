//! Терминалы: у каждого своё соединение и свой поток, пока он открыт.
//!
//! Модуль не знает о Tauri: вывод и конец терминала уходят в переданную
//! функцию. Чтение и ввод ведёт `terminal/session.rs`, а что в терминале
//! работает, узнаёт `terminal/job.rs`.

mod job;
#[cfg(test)]
mod live_tests;
mod models;
mod session;

pub(crate) use self::models::*;
pub(crate) use self::session::TerminalSignal;

use self::session::{Order, Wire};
use crate::long_session::{Control, OpenSessions};
use crate::ssh::{Operation, SshClient};
use crate::storage::Store;
use crate::terminal_failure::{TerminalFailure, TerminalReason};
use crate::AppError;
use ssh2::{Channel, ExtendedData};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// Сколько байт ввода может ждать программу, которая его не читает.
const INPUT_LIMIT: usize = 1 << 20;
/// Сколько ждать ответа о том, что работает в терминале. Поток терминала мог
/// застрять на мёртвой связи, поэтому срок держит и тот, кто спрашивает.
const JOB_PATIENCE: Duration = Duration::from_secs(2);

/// Управление открытым терминалом.
#[derive(Clone)]
pub(crate) struct Terminal {
    orders: mpsc::Sender<Order>,
    /// Принятый, но ещё не отправленный ввод, байт.
    pending_input: Arc<AtomicUsize>,
    /// Отправленный интерфейсу, но ещё не показанный вывод, байт.
    unseen: Arc<AtomicUsize>,
    /// Вместо оболочки работает команда: пока терминал открыт, она не закончилась.
    runs_command: bool,
}

impl Control for Terminal {
    fn close(&self) {
        let _ = self.orders.send(Order::Close);
    }
}

/// Открытые терминалы.
pub(crate) type Terminals = OpenSessions<Terminal>;

/// Отказ: терминал уже закончился.
fn gone() -> AppError {
    TerminalFailure::new(TerminalReason::Gone, "").into()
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
    let ScreenSize { cols, rows } = request.size.usable();
    SshClient::request_pty(&mut channel, cols, rows).map_err(refused)?;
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

/// Открывает терминал на соединении, которое принадлежит ему одному. `emit`
/// вызывается из потока терминала с каждой порцией вывода и один раз с концом.
pub(crate) fn start(
    store: &Store,
    terminals: &Terminals,
    request: &TerminalRequest,
    operation_id: Option<&str>,
    emit: impl Fn(TerminalSignal) + Send + 'static,
) -> Result<(), AppError> {
    let operation = Operation::begin(operation_id);
    let cancellation = operation.cancellation();
    let profile = store.get_server(&request.server_id)?;
    let mut client = SshClient::connect_with_cancellation(&profile, cancellation, store)?;
    let channel = open_channel(&mut client, request)?;
    client.set_nonblocking();
    cancellation.check()?;

    let (orders, received) = mpsc::channel();
    let terminal = Terminal {
        orders,
        pending_input: Arc::default(),
        unseen: Arc::default(),
        runs_command: command_of(request).is_some(),
    };
    let (pending_input, unseen) = (terminal.pending_input.clone(), terminal.unseen.clone());
    let wire = Wire::new(client, channel, received, pending_input, unseen);
    terminals.run(
        &request.session_id,
        &request.server_id,
        terminal,
        emit,
        |emit| wire.run(emit),
    )
}

/// Отправляет ввод программе. Отказ — терминал закончился, или программа давно не
/// читает и очередь полна: тогда не принято ничего.
pub(crate) fn input(terminals: &Terminals, id: &str, text: String) -> Result<(), AppError> {
    let terminal = terminals.find(id).ok_or_else(gone)?;
    let size = text.len();
    reserve_input(&terminal.pending_input, size)
        .map_err(|()| TerminalFailure::new(TerminalReason::InputFull, ""))?;
    terminal
        .orders
        .send(Order::Input(text.into_bytes()))
        .map_err(|_| gone())
}

/// Сообщает программе новый размер экрана.
pub(crate) fn resize(terminals: &Terminals, id: &str, size: ScreenSize) -> Result<(), AppError> {
    let terminal = terminals.find(id).ok_or_else(gone)?;
    terminal
        .orders
        .send(Order::Resize(size.usable()))
        .map_err(|_| gone())
}

/// Интерфейс показал столько байт вывода: можно читать дальше. О закрытом
/// терминале сообщать уже некому, и это не ошибка.
pub(crate) fn seen(terminals: &Terminals, id: &str, size: usize) {
    if let Some(terminal) = terminals.find(id) {
        // Больше отправленного показать нельзя.
        let _ = change(&terminal.unseen, |unseen| Some(unseen.saturating_sub(size)));
    }
}

/// Что работает в терминале. Законченный терминал свободен; без ответа за две
/// секунды — неизвестно.
pub(crate) fn job(terminals: &Terminals, id: &str) -> TerminalJob {
    let Some(terminal) = terminals.find(id) else {
        return TerminalJob::Idle;
    };
    if terminal.runs_command {
        return TerminalJob::Running { name: None };
    }
    let (answer, answered) = mpsc::channel();
    if terminal.orders.send(Order::Job(answer)).is_err() {
        return TerminalJob::Idle;
    }
    answered
        .recv_timeout(JOB_PATIENCE)
        .unwrap_or(TerminalJob::Unknown)
}

/// Занимает место в очереди ввода; ошибка — места нет.
fn reserve_input(pending: &AtomicUsize, length: usize) -> Result<(), ()> {
    change(pending, |current| {
        current
            .checked_add(length)
            .filter(|next| *next <= INPUT_LIMIT)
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
        assert_eq!(reserve_input(&pending, INPUT_LIMIT), Ok(()));
        assert_eq!(reserve_input(&pending, 1), Err(()));
        assert_eq!(pending.load(Ordering::Relaxed), INPUT_LIMIT);
        assert_eq!(reserve_input(&pending, usize::MAX), Err(()));
    }

    /// Закрытый терминал свободен, а ввод в него — отказ с причиной.
    #[test]
    fn a_terminal_that_is_gone_is_told() {
        let terminals = Terminals::default();
        assert_eq!(job(&terminals, "x"), TerminalJob::Idle);
        let error = input(&terminals, "x", "ls".to_string()).unwrap_err();
        assert_eq!(
            TerminalFailure::of(&error).unwrap().reason,
            TerminalReason::Gone
        );
        seen(&terminals, "x", 5);
        terminals.close("x");
    }
}
