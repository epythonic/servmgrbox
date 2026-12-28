//! Передача данных между каналом SSH и сокетом в обе стороны.

use super::sessions::Link;
use crate::ssh::exchange::{Exchange, Flow, SSH_WOULD_BLOCK};
use crate::AppError;
use std::io::Read;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

/// Передаёт данные между каналом SSH и сокетом, пока обе стороны не закончат,
/// сервер не закроет канал или его сеанс `link` не закончится. Сессия канала уже
/// неблокирующая. Сеанс узнаёт о каждой передаче: по ней видно, что связь жива.
///
/// Направления независимы: клиент, закончивший отправку, всё равно получает
/// ответ целиком.
pub(super) fn pump(
    mut channel: ssh2::Channel,
    mut socket: TcpStream,
    link: &Link,
) -> Result<(), AppError> {
    socket
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let mut exchange = Exchange::new();
    let result = carry(&mut channel, &mut socket, &mut exchange, link);
    // Клиент не должен ждать, пока закроется канал.
    drop(socket);
    release(&mut channel, &mut exchange.into_outgoing(), &link.alive);
    result
}

/// Закрывает канал и ждёт подтверждения сервера, пока сеанс жив.
///
/// Каналы делят одну сессию. Пакет, отправленный не
/// целиком, libssh2 хранит до повтора той же операции, а остальным каналам до
/// этого отказывает, поэтому бросить канал на полпути нельзя: туннель встал бы
/// целиком. Канал без подтверждения остался бы в памяти до конца сессии.
fn release(channel: &mut ssh2::Channel, unsent: &mut Flow, alive: &AtomicBool) {
    let mut scratch = [0u8; 32 * 1024];
    while alive.load(Ordering::SeqCst) {
        // Чтение тоже отправляет пакеты, и начатый надо закончить. Сами данные
        // уже никому не нужны.
        let _ = channel.read(&mut scratch);
        // При нулевом окне пакет не мог быть начат, а ждать окна можно вечно.
        let unfinished = unsent.blocked && channel.write_window().remaining > 0;
        if !unfinished || !matches!(unsent.drain_into(channel), Ok(0)) {
            unsent.blocked = false;
            match channel.close() {
                Err(error) if error.code() == SSH_WOULD_BLOCK => {}
                _ => return,
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Закрывает канал, который не понадобился.
pub(super) fn abandon(mut channel: ssh2::Channel, alive: &AtomicBool) {
    release(&mut channel, &mut Flow::default(), alive);
}

/// Цикл передачи для `pump`.
fn carry(
    channel: &mut ssh2::Channel,
    socket: &mut TcpStream,
    exchange: &mut Exchange,
    link: &Link,
) -> Result<(), AppError> {
    while link.is_alive() && !exchange.is_finished() {
        let moved = exchange.step(channel, socket)?;
        if moved.sent > 0 {
            link.sent(moved.sent);
        }
        if moved.received > 0 {
            link.received();
        }
        // Сервер закрыл канал целиком: клиента, который ещё не закончил,
        // никто не слушает.
        if exchange.far_is_delivered() && channel.wait_close().is_ok() {
            break;
        }
        exchange.rest();
    }
    Ok(())
}
