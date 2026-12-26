//! Что работает в терминале прямо сейчас.
//!
//! Спрашивает второй канал того же соединения: оболочка терминала — брат
//! скрипта по процессу sshd (`scripts/terminal_job.sh`).

use crate::long_session::{asks_to_wait, io_asks_to_wait, read_ready, POLL_INTERVAL};
use crate::models::TerminalJob;
use crate::ssh::{sanitize_remote_message, SshClient};
use std::io::Write;
use std::thread;
use std::time::{Duration, Instant};

/// Скрипт; его же проверяют сценарии в `scripts/access/`.
const SCRIPT: &str = include_str!("../scripts/terminal_job.sh");
/// Чем он выполняется.
const SHELL: &str = "env LC_ALL=C sh -s";
/// Срок всего ответа: всё это время терминал не читается.
const PATIENCE: Duration = Duration::from_millis(1500);
/// Предел ответа: в нём одна строка.
const ANSWER_LIMIT: usize = 4 * 1024;

/// Разбирает ответ скрипта. Перед ним могут стоять строки оболочки входа.
fn parse(output: &str) -> TerminalJob {
    let line = output.trim_end().lines().last().unwrap_or_default();
    let (word, name) = line.split_once(' ').unwrap_or((line, ""));
    match word {
        "idle" => TerminalJob::Idle,
        "running" => {
            let name = sanitize_remote_message(name.trim());
            TerminalJob::Running {
                name: (!name.is_empty()).then_some(name),
            }
        }
        _ => TerminalJob::Unknown,
    }
}

/// Повторяет вызов libssh2, пока он просит подождать. `None` — отказ или срок.
fn retry<T>(until: Instant, mut call: impl FnMut() -> Result<T, ssh2::Error>) -> Option<T> {
    loop {
        match call() {
            Ok(value) => return Some(value),
            Err(error) if asks_to_wait(&error) && Instant::now() < until => {
                thread::sleep(POLL_INTERVAL);
            }
            Err(_) => return None,
        }
    }
}

/// Спрашивает сервер. Соединение не ждёт (`set_nonblocking`), и незаконченной
/// записи в нём нет.
pub(super) fn read(client: &mut SshClient) -> TerminalJob {
    ask(client, Instant::now() + PATIENCE).map_or(TerminalJob::Unknown, |output| parse(&output))
}

/// Запускает скрипт и возвращает его вывод; `None` — сервер отказал или не
/// успел.
fn ask(client: &mut SshClient, until: Instant) -> Option<String> {
    let session = client.session_mut();
    let mut channel = retry(until, || session.channel_session())?;
    retry(until, || channel.exec(SHELL))?;
    let mut rest = SCRIPT.as_bytes();
    while !rest.is_empty() {
        match channel.write(rest) {
            Ok(size) => rest = &rest[size..],
            Err(error) if io_asks_to_wait(&error) && Instant::now() < until => {
                thread::sleep(POLL_INTERVAL);
            }
            Err(_) => return None,
        }
    }
    retry(until, || channel.send_eof())?;
    let mut output = Vec::new();
    while !channel.eof() {
        let moved = read_ready(&mut channel, &mut output, ANSWER_LIMIT).ok()?;
        if output.len() > ANSWER_LIMIT || Instant::now() >= until {
            return None;
        }
        if !moved {
            thread::sleep(POLL_INTERVAL);
        }
    }
    let _ = retry(until, || channel.close());
    Some(String::from_utf8_lossy(&output).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ скрипта, шум перед ним и чужое слово.
    #[test]
    fn the_answer_is_read() {
        let running = |name: Option<&str>| TerminalJob::Running {
            name: name.map(str::to_string),
        };
        assert_eq!(parse("idle\n"), TerminalJob::Idle);
        assert_eq!(parse("Welcome!\nrunning vim\n"), running(Some("vim")));
        assert_eq!(
            parse("running tmux: client\n"),
            running(Some("tmux: client"))
        );
        assert_eq!(parse("running\n"), running(None));
        for odd in ["", "unknown\n", "sh: not found\n"] {
            assert_eq!(parse(odd), TerminalJob::Unknown, "{odd}");
        }
    }
}
