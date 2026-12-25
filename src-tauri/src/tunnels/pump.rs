//! Передача данных между каналом SSH и сокетом в обе стороны.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

/// Сколько непереданных данных копить в одну сторону.
const BUFFER_LIMIT: usize = 256 * 1024;
/// Код libssh2 «операция ещё не завершена» в неблокирующем режиме.
pub(super) const SSH_WOULD_BLOCK: ssh2::ErrorCode = ssh2::ErrorCode::Session(-37);

/// Одно направление передачи.
#[derive(Default)]
pub(super) struct Flow {
    /// Прочитано, но ещё не отдано.
    buffer: Vec<u8>,
    /// Последняя отправка не прошла: получатель пока не готов.
    blocked: bool,
    /// Источник закончил отправку.
    source_done: bool,
    /// Получателю передано всё, включая конец данных.
    finished: bool,
}

impl Flow {
    /// Можно ли читать ещё.
    fn wants_more(&self) -> bool {
        !self.source_done && self.buffer.len() < BUFFER_LIMIT
    }

    /// Всё отдано, осталось сообщить получателю о конце.
    fn is_drained(&self) -> bool {
        self.source_done && self.buffer.is_empty() && !self.finished
    }

    /// Отдаёт накопленное; сообщает, сдвинулось ли дело.
    fn drain_into(&mut self, target: &mut impl Write) -> std::io::Result<bool> {
        if self.buffer.is_empty() {
            return Ok(false);
        }
        match target.write(&self.buffer) {
            Ok(0) => Err(ErrorKind::WriteZero.into()),
            Ok(size) => {
                self.buffer.drain(..size);
                self.blocked = false;
                Ok(true)
            }
            Err(error) if is_not_ready(&error) => {
                self.blocked = true;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
}

/// Операция не удалась только потому, что данных или места пока нет.
pub(super) fn is_not_ready(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

/// Передаёт данные между каналом SSH и сокетом, пока обе стороны не закончат,
/// сервер не закроет канал или туннель не остановят. Сессия канала уже
/// неблокирующая. `sent` поднимается, когда в канал ушли данные.
///
/// Направления независимы: клиент, закончивший отправку, всё равно получает
/// ответ целиком.
pub(super) fn pump(
    mut channel: ssh2::Channel,
    mut socket: TcpStream,
    running: &AtomicBool,
    sent: &AtomicBool,
) -> Result<(), String> {
    socket
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let mut to_ssh = Flow::default();
    let result = exchange(&mut channel, &mut socket, &mut to_ssh, running, sent);
    // Клиент не должен ждать, пока закроется канал.
    drop(socket);
    release(&mut channel, &mut to_ssh, running);
    result
}

/// Закрывает канал и ждёт подтверждения сервера, пока туннель работает.
///
/// В обратном туннеле все каналы делят одну сессию. Пакет, отправленный не
/// целиком, libssh2 хранит до повтора той же операции, а остальным каналам до
/// этого отказывает, поэтому бросить канал на полпути нельзя: туннель встал бы
/// целиком. Канал без подтверждения остался бы в памяти до конца сессии.
pub(super) fn release(channel: &mut ssh2::Channel, to_ssh: &mut Flow, running: &AtomicBool) {
    let mut scratch = [0u8; 32 * 1024];
    while running.load(Ordering::SeqCst) {
        // Чтение тоже отправляет пакеты, и начатый надо закончить. Сами данные
        // уже никому не нужны.
        let _ = channel.read(&mut scratch);
        // При нулевом окне пакет не мог быть начат, а ждать окна можно вечно.
        let unfinished = to_ssh.blocked && channel.write_window().remaining > 0;
        if !unfinished || !matches!(to_ssh.drain_into(channel), Ok(false)) {
            to_ssh.blocked = false;
            match channel.close() {
                Err(error) if error.code() == SSH_WOULD_BLOCK => {}
                _ => return,
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Цикл передачи для `pump`.
fn exchange(
    channel: &mut ssh2::Channel,
    socket: &mut TcpStream,
    to_ssh: &mut Flow,
    running: &AtomicBool,
    sent: &AtomicBool,
) -> Result<(), String> {
    let mut chunk = [0u8; 32 * 1024];
    let mut to_socket = Flow::default();
    while running.load(Ordering::SeqCst) && !(to_ssh.finished && to_socket.finished) {
        let mut progressed = false;
        if to_ssh.wants_more() {
            match socket.read(&mut chunk) {
                Ok(size) => {
                    to_ssh.source_done = size == 0;
                    to_ssh.buffer.extend_from_slice(&chunk[..size]);
                    progressed = true;
                }
                Err(error) if is_not_ready(&error) => {}
                Err(error) => return Err(format!("Tunnel socket read failed: {error}")),
            }
        }
        if to_ssh
            .drain_into(channel)
            .map_err(|error| format!("Tunnel SSH write failed: {error}"))?
        {
            sent.store(true, Ordering::SeqCst);
            progressed = true;
        }
        if to_ssh.is_drained() {
            match channel.send_eof() {
                Ok(()) => to_ssh.finished = true,
                Err(error) if error.code() == SSH_WOULD_BLOCK => {}
                Err(error) => return Err(format!("Tunnel SSH write failed: {error}")),
            }
        }
        if to_socket.wants_more() {
            match channel.read(&mut chunk) {
                // Ноль байт бывает и без конца данных, поэтому решает `eof`.
                Ok(0) => to_socket.source_done = channel.eof(),
                Ok(size) => {
                    to_socket.buffer.extend_from_slice(&chunk[..size]);
                    progressed = true;
                }
                Err(error) if is_not_ready(&error) => {}
                Err(error) => return Err(format!("Tunnel SSH read failed: {error}")),
            }
        }
        progressed |= to_socket
            .drain_into(socket)
            .map_err(|error| format!("Tunnel socket write failed: {error}"))?;
        if to_socket.is_drained() {
            // Клиент мог уже закрыть соединение: сообщать тогда некому.
            let _ = socket.shutdown(Shutdown::Write);
            to_socket.finished = true;
        }
        // Сервер закрыл канал целиком: клиента, который ещё не закончил,
        // никто не слушает.
        if to_socket.finished && channel.wait_close().is_ok() {
            break;
        }
        if !progressed {
            thread::sleep(Duration::from_millis(4));
        }
    }
    Ok(())
}
