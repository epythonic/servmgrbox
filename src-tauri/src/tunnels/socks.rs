//! Рукопожатие SOCKS5 (RFC 1928): команда CONNECT без аутентификации.

use super::pump::is_not_ready;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, Shutdown, TcpStream};
use std::time::{Duration, Instant};

/// Срок на всё рукопожатие.
pub(super) const SOCKS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Сколько ждать, пока клиент прочитает отказ и закроет соединение.
const SOCKS_REFUSAL_TIMEOUT: Duration = Duration::from_secs(1);
/// Ответы SOCKS5 (раздел 6).
pub(super) const SOCKS_SUCCEEDED: u8 = 0;
pub(super) const SOCKS_GENERAL_FAILURE: u8 = 1;
pub(super) const SOCKS_CONNECTION_REFUSED: u8 = 5;
const SOCKS_UNKNOWN_COMMAND: u8 = 7;
const SOCKS_UNKNOWN_ADDRESS_TYPE: u8 = 8;

/// Чтение с общим сроком: клиент, присылающий по байту, не продлевает его.
struct Deadline<'a> {
    stream: &'a mut TcpStream,
    until: Instant,
}

impl Deadline<'_> {
    /// Читает ровно `N` байт.
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut bytes = [0; N];
        self.fill(&mut bytes)?;
        Ok(bytes)
    }

    /// Читает столько байт, сколько указано в первом из них.
    fn counted(&mut self) -> Result<Vec<u8>, String> {
        let [length] = self.bytes()?;
        let mut bytes = vec![0; length.into()];
        self.fill(&mut bytes)?;
        Ok(bytes)
    }

    /// Заполняет буфер или сообщает об истёкшем сроке.
    fn fill(&mut self, mut buffer: &mut [u8]) -> Result<(), String> {
        while !buffer.is_empty() {
            let left = self.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("The SOCKS client did not finish its request in time".to_string());
            }
            self.stream
                .set_read_timeout(Some(left))
                .map_err(|error| error.to_string())?;
            match self.stream.read(buffer) {
                Ok(0) => return Err("The SOCKS client disconnected".to_string()),
                Ok(size) => buffer = &mut buffer[size..],
                // Истёкший срок чтения проверит следующий проход.
                Err(error) if is_not_ready(&error) || error.kind() == ErrorKind::TimedOut => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(())
    }
}

/// Ответ на запрос SOCKS5. Адрес в нём нулевой: клиенту он не нужен.
pub(super) fn socks_message(code: u8) -> [u8; 10] {
    [5, code, 0, 1, 0, 0, 0, 0, 0, 0]
}

/// Отправляет отказ и ждёт, пока клиент закроет соединение. Если закрыть его
/// с непрочитанным остатком запроса, клиент получит сброс вместо ответа.
pub(super) fn refuse(stream: &mut TcpStream, message: &[u8]) {
    if stream.write_all(message).is_err() || stream.shutdown(Shutdown::Write).is_err() {
        return;
    }
    let mut rest = Deadline {
        stream,
        until: Instant::now() + SOCKS_REFUSAL_TIMEOUT,
    };
    while rest.bytes::<1>().is_ok() {}
}

/// Проводит рукопожатие SOCKS5 и возвращает цель. Имя хоста не разрешается:
/// это сделает сервер. Об отказе по содержанию запроса клиент получает ответ.
pub(super) fn socks_target(
    stream: &mut TcpStream,
    timeout: Duration,
) -> Result<(String, u16), String> {
    let mut input = Deadline {
        stream,
        until: Instant::now() + timeout,
    };
    if input.bytes()? != [5] {
        return Err("Only SOCKS5 is supported".to_string());
    }
    if !input.counted()?.contains(&0) {
        refuse(input.stream, &[5, 0xff]);
        return Err("SOCKS client requires authentication".to_string());
    }
    input
        .stream
        .write_all(&[5, 0])
        .map_err(|error| error.to_string())?;
    let [_, command, _, address_type] = input.bytes()?;
    if command != 1 {
        refuse(input.stream, &socks_message(SOCKS_UNKNOWN_COMMAND));
        return Err("Only SOCKS CONNECT is supported".to_string());
    }
    let host = match address_type {
        1 => Ipv4Addr::from(input.bytes::<4>()?).to_string(),
        3 => String::from_utf8(input.counted()?)
            .ok()
            .filter(|host| !host.is_empty())
            .ok_or_else(|| {
                refuse(input.stream, &socks_message(SOCKS_GENERAL_FAILURE));
                "Invalid SOCKS host".to_string()
            })?,
        4 => Ipv6Addr::from(input.bytes::<16>()?).to_string(),
        _ => {
            refuse(input.stream, &socks_message(SOCKS_UNKNOWN_ADDRESS_TYPE));
            return Err("Invalid SOCKS address".to_string());
        }
    };
    Ok((host, u16::from_be_bytes(input.bytes()?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tunnels::{accept_client, loopback_bind_addresses};
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    /// Клиент и принятое туннелем соединение с ним. Слушающий сокет
    /// неблокирующий, как в `run_local`.
    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        assert!(accept_client(&listener).unwrap().is_none());
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let accepted = loop {
            if let Some(socket) = accept_client(&listener).unwrap() {
                break socket;
            }
            thread::sleep(Duration::from_millis(5));
        };
        (client, accepted)
    }

    /// Проводит рукопожатие с клиентом, который присылает `parts` с паузами.
    /// Возвращает цель и всё, что получил клиент.
    fn handshake(parts: &'static [&'static [u8]]) -> (Result<(String, u16), String>, Vec<u8>) {
        let (mut client, mut accepted) = pair();
        let server = thread::spawn(move || socks_target(&mut accepted, Duration::from_secs(5)));
        for part in parts {
            // Паузы заставляют читать то, чего ещё нет: на macOS соединение без
            // возврата в блокирующий режим здесь обрывалось.
            thread::sleep(Duration::from_millis(30));
            client.write_all(part).unwrap();
        }
        let mut received = Vec::new();
        // Сброс соединения вместо ответа — ошибка туннеля.
        client.read_to_end(&mut received).unwrap();
        drop(client);
        (server.join().unwrap(), received)
    }

    /// Адреса всех видов читаются, даже если приходят по частям.
    #[test]
    fn socks_targets_of_every_kind_are_read() {
        let target = |host: &str, port| Ok((host.to_string(), port));
        let (result, received) = handshake(&[
            b"\x05",
            b"\x01\x00",
            b"\x05\x01\x00\x01\x0a\x00",
            b"\x00\x05\x00\x50",
        ]);
        assert_eq!((result, received), (target("10.0.0.5", 80), vec![5, 0]));
        let (result, _) = handshake(&[b"\x05\x02\x02\x00\x05\x01\x00\x03\x03web\x1f\x90"]);
        assert_eq!(result, target("web", 8080));
        let (result, _) = handshake(&[
            b"\x05\x01\x00\x05\x01\x00\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            b"\x01\x00\x16",
        ]);
        assert_eq!(result, target("::1", 22));
    }

    /// Отказ называет причину кодом SOCKS5; чужой протокол просто закрывается.
    #[test]
    fn unsupported_socks_requests_are_refused() {
        let refused = |code| vec![5, 0, 5, code, 0, 1, 0, 0, 0, 0, 0, 0];
        let cases: [(&'static [&'static [u8]], Vec<u8>); 5] = [
            (&[b"G"], vec![]),
            (&[b"\x05\x01\x02"], vec![5, 0xff]),
            (
                &[b"\x05\x01\x00\x05\x03\x00\x01\x0a\x00\x00\x05\x00\x50"],
                refused(SOCKS_UNKNOWN_COMMAND),
            ),
            (
                &[b"\x05\x01\x00\x05\x01\x00\x09\x01\x02"],
                refused(SOCKS_UNKNOWN_ADDRESS_TYPE),
            ),
            (
                &[b"\x05\x01\x00\x05\x01\x00\x03\x00\x00\x50"],
                refused(SOCKS_GENERAL_FAILURE),
            ),
        ];
        for (request, reply) in cases {
            let (result, received) = handshake(request);
            assert!(result.is_err(), "{request:?}");
            assert_eq!(received, reply, "{request:?}");
        }
    }

    /// Срок общий: клиент, присылающий по байту, его не продлевает.
    #[test]
    fn a_slow_socks_client_runs_out_of_time() {
        let (mut client, mut accepted) = pair();
        let started = Instant::now();
        let server = thread::spawn(move || socks_target(&mut accepted, Duration::from_millis(300)));
        for byte in b"\x05\x20" {
            client.write_all(&[*byte]).unwrap();
        }
        while !server.is_finished() && started.elapsed() < Duration::from_secs(5) {
            let _ = client.write_all(&[0]);
            thread::sleep(Duration::from_millis(40));
        }
        assert!(server.join().unwrap().unwrap_err().contains("in time"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// SOCKS5 слушает только локальные адреса.
    #[test]
    fn socks_is_bound_to_loopback_only() {
        assert!(loopback_bind_addresses("127.0.0.1", 1080).is_ok());
        assert!(loopback_bind_addresses("::1", 1080).is_ok());
        assert!(loopback_bind_addresses("0.0.0.0", 1080).is_err());
        assert!(loopback_bind_addresses("192.0.2.1", 1080).is_err());
    }
}
