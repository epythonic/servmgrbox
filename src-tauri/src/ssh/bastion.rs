//! Проход через промежуточный сервер. Соединение с целью идёт по каналу
//! промежуточного, а libssh2 нужен обычный сокет, поэтому между ними стоит
//! ретранслятор: пара сокетов внутри этого компьютера и поток, который передаёт
//! данные.

use super::exchange::{Exchange, FarSide, NearSide};
use super::operations::Cancellation;
use super::{SshClient, KEEPALIVE_INTERVAL_SECONDS};
use crate::models::ServerProfile;
use crate::AppError;
use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Сколько промежуточный сервер ждёт цель после того, как соединение с ней здесь
/// закрыто: она может зависнуть и конца не подтвердить.
const CLOSING_PATIENCE: Duration = Duration::from_secs(3);
/// Сколько молчания промежуточный сервер терпит без напоминания.
const KEEPALIVE: Duration = Duration::from_secs(KEEPALIVE_INTERVAL_SECONDS as u64);

/// За чем следит ретранслятор, кроме самих сторон: за отменой подключения, ради
/// которого путь открыт. После входа на цель отмена его уже не касается: отменённая
/// работа должна ещё сказать серверу, что её прекращают, а соединением потом
/// пользуются другие.
#[derive(Clone)]
pub(super) struct WayGuard {
    cancellation: Cancellation,
    is_released: Arc<AtomicBool>,
}

impl WayGuard {
    /// Следит за этой отменой.
    pub(super) fn new(cancellation: &Cancellation) -> Self {
        Self {
            cancellation: cancellation.clone(),
            is_released: Arc::default(),
        }
    }

    /// Больше не следит: подключение закончено.
    pub(super) fn release(&self) {
        self.is_released.store(true, Ordering::SeqCst);
    }

    /// Ошибка «отменено», если путь больше не нужен.
    fn check(&self) -> Result<(), AppError> {
        if self.is_released.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.cancellation.check()
    }
}

/// Открывает путь к цели через вошедший промежуточный сервер. Соединение с ним
/// живёт, пока цель не закроет свою сторону, не закрыт возвращённый сокет или путь не
/// отменён.
pub(super) fn stream(
    mut bastion: SshClient,
    target: &ServerProfile,
    guard: WayGuard,
) -> Result<TcpStream, AppError> {
    guard.check()?;
    let mut channel = bastion.direct_tcpip(&target.host, target.port)?;
    let (ours, mut relay) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(pair)
        .and_then(|pair| pair.1.set_nonblocking(true).map(|()| pair))
        .map_err(|error| format!("Could not prepare the bastion relay: {error}"))?;
    bastion.set_nonblocking();
    thread::spawn(move || {
        let remind = || bastion.remind();
        match carry(&mut channel, &mut relay, &guard, remind) {
            Err(error) if !error.is_cancelled() => {
                eprintln!("servmgrbox bastion relay closed: {error}");
            }
            // Просьба прекратить — обычный конец ретранслятора.
            _ => {}
        }
    });
    Ok(ours)
}

/// Два конца одного соединения внутри этого компьютера. К открытому порту может
/// успеть подключиться и чужая программа, а путь за промежуточный сервер ей не
/// предназначен: принимается только своё соединение.
fn pair(listener: TcpListener) -> io::Result<(TcpStream, TcpStream)> {
    let ours = TcpStream::connect(listener.local_addr()?)?;
    let own_address = ours.local_addr()?;
    loop {
        let (other, from) = listener.accept()?;
        if from == own_address {
            // Пакеты SSH и так собраны целиком, копить их незачем.
            ours.set_nodelay(true)?;
            other.set_nodelay(true)?;
            return Ok((ours, other));
        }
    }
}

/// Передаёт данные, пока одна из сторон не закроется. `remind` напоминает о
/// соединении промежуточному серверу, когда данных давно нет.
fn carry(
    far: &mut impl FarSide,
    near: &mut impl NearSide,
    guard: &WayGuard,
    mut remind: impl FnMut() -> Result<(), AppError>,
) -> Result<(), AppError> {
    let mut exchange = Exchange::new();
    let mut reminded_at = Instant::now();
    let mut closed_at: Option<Instant> = None;
    loop {
        guard.check()?;
        let step = exchange.step(far, near);
        if exchange.near_is_done() {
            // Сокет закрывают только целиком: ответа здесь уже никто не прочтёт,
            // и обрыв любой из сторон — тоже конец.
            let closed_at = *closed_at.get_or_insert_with(Instant::now);
            if step.is_err() || closed_at.elapsed() >= CLOSING_PATIENCE {
                return Ok(());
            }
        }
        step?;
        if exchange.far_is_delivered() {
            return Ok(());
        }
        // Пока данные идут, напоминать незачем, а полный буфер отправки мог бы
        // принять напоминание не целиком.
        if exchange.quiet_for() >= KEEPALIVE && reminded_at.elapsed() >= KEEPALIVE {
            remind()?;
            reminded_at = Instant::now();
        }
        exchange.rest();
    }
}

/// Называет промежуточный сервер в его ошибке. Отмена, вопрос о ключе сервера и
/// просьба о мастер-пароле остаются как есть: по ним интерфейс спрашивает
/// пользователя. Причина сбоя подключения остаётся причиной промежуточного
/// сервера и получает имя сервера, к которому из-за неё не подключились; в
/// цепочке это имя перезаписывается до конечного.
pub(super) fn explained(name: &str, target: &str, error: AppError) -> AppError {
    let through = |message: &str| format!("Could not connect through {name}: {message}");
    match error {
        AppError::ConnectionFailed(mut failure) => {
            failure.target = Some(target.to_string());
            failure.message = through(&failure.message);
            AppError::ConnectionFailed(failure)
        }
        AppError::Message { message } => through(&message).into(),
        decided => decided,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod live_tests;
