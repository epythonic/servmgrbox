//! Проверки входа, связь с которым пропадает посередине, на тестовом сервере.

use super::*;
use crate::app_error::Refusal;
use crate::ssh::live_tests::{Live, PLAIN};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

/// Чем заканчивается соединение посреди входа.
#[derive(Clone, Copy, PartialEq)]
enum Loss {
    /// Сервер замолчал, соединение не закрыто.
    Silence,
    /// Соединение закрыто.
    Closed,
}

/// Начинает вход на `PLAIN`, когда рукопожатие уже прошло, а соединение
/// пропало, и возвращает названный шаг. С `asks_first` связь пропадает уже на
/// вопросе о способах входа. Настоящий сервер стоит за
/// посредником: иначе сеть не оборвать в нужный миг.
fn step_of_a_lost_login(profile: &ServerProfile, loss: Loss, asks_first: bool) -> ConnectionStep {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (relay, _) = listener.accept().unwrap();
    let server = TcpStream::connect(("127.0.0.1", PLAIN)).unwrap();
    let lost = Arc::new(AtomicBool::new(false));
    let threads = [(&relay, &server), (&server, &relay)].map(|(from, to)| {
        let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
        let lost = lost.clone();
        thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(size @ 1..) = from.read(&mut buffer) {
                if !lost.load(Ordering::SeqCst) && to.write_all(&buffer[..size]).is_err() {
                    break;
                }
            }
        })
    });
    let mut session = Session::new().unwrap();
    session.set_tcp_stream(near);
    session.handshake().unwrap();
    session.set_timeout(700);
    lost.store(true, Ordering::SeqCst);
    if loss == Loss::Closed {
        relay.shutdown(std::net::Shutdown::Both).unwrap();
    }
    let error = if asks_first {
        ask_login_kinds(&session, profile).map(|_| ())
    } else {
        with_password(&session, profile, "servmgrbox123", None)
    }
    .unwrap_err();
    let _ = relay.shutdown(std::net::Shutdown::Both);
    let _ = server.shutdown(std::net::Shutdown::Both);
    for thread in threads {
        thread.join().unwrap();
    }
    ConnectionFailure::of(&error)
        .unwrap_or_else(|| panic!("{error}"))
        .step
}

/// Связь, пропавшая во время входа, — не отказ сервера: пароль и ключ
/// остаются верными, и пользователь не должен идти их менять.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_connection_lost_during_the_login_is_not_a_rejection() {
    let live = Live::new();
    let profile = live.server(PLAIN, None);
    for asks_first in [true, false] {
        for (loss, step) in [
            (Loss::Silence, ConnectionStep::Timeout),
            (Loss::Closed, ConnectionStep::Handshake),
        ] {
            assert_eq!(step_of_a_lost_login(&profile, loss, asks_first), step);
        }
    }
}
