//! Проверки прохода через промежуточный сервер без сети.

use super::super::exchange::tests::{data, Slow};
use super::*;
use std::io::{Read, Write};

/// Передаёт данные между этими сторонами без напоминаний.
fn relay(far: &mut Slow, near: &mut Slow, cancellation: &Cancellation) -> Result<(), AppError> {
    carry(far, near, cancellation, || Ok(()))
}

/// Конец отправки у цели закрывает путь, но сначала всё, что она отправила, доходит
/// сюда, даже если читают здесь медленно.
#[test]
fn everything_the_target_said_arrives_before_the_end() {
    let mut far = Slow::new(data(400_000), 32 * 1024, 1);
    let mut near = Slow::new(Vec::new(), 1000, 2);
    near.ends = false;
    relay(&mut far, &mut near, &Cancellation::default()).unwrap();
    assert!(near.got == data(400_000) && near.told);
}

/// Закрытое здесь соединение не ждёт зависшую цель дольше срока, а то, что было
/// отправлено до закрытия, уходит.
#[test]
fn a_silent_target_is_waited_for_only_so_long() {
    let mut far = Slow::new(Vec::new(), 100, 1);
    far.ends = false;
    let mut near = Slow::new(b"last words".to_vec(), 100, 1);
    let since = Instant::now();
    relay(&mut far, &mut near, &Cancellation::default()).unwrap();
    assert!(since.elapsed() >= CLOSING_PATIENCE);
    assert!(since.elapsed() < CLOSING_PATIENCE * 2);
    assert_eq!(far.got, b"last words");
    assert!(far.told);
}

/// Просьба прекратить закрывает путь, по которому ничего не идёт.
#[test]
fn a_request_to_stop_closes_a_quiet_way() {
    let (mut far, mut near) = (Slow::new(Vec::new(), 1, 1), Slow::new(Vec::new(), 1, 1));
    (far.ends, near.ends) = (false, false);
    let cancellation = Cancellation::default();
    let asked = cancellation.clone();
    let since = Instant::now();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        asked.request();
    });
    let ended = relay(&mut far, &mut near, &cancellation);
    assert_eq!(ended, Err(AppError::CANCELLED));
    assert!(since.elapsed() < Duration::from_secs(2));
}

/// Чужая программа, успевшая подключиться к порту первой, пути не получает.
#[test]
fn a_stranger_on_the_local_port_is_not_let_in() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut stranger = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (mut ours, mut other) = pair(listener).unwrap();
    ours.write_all(b"ours").unwrap();
    let mut heard = [0; 4];
    other.read_exact(&mut heard).unwrap();
    assert_eq!(&heard, b"ours");
    // Соединение чужого закрыто, и данных в нём нет.
    stranger
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert_eq!(stranger.read(&mut heard).unwrap_or(0), 0);
}
