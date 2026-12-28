//! Проверки прохода через промежуточный сервер без сети.

use super::super::exchange::tests::{data, Slow};
use super::super::failure::tests::failing_profile;
use super::*;
use crate::app_error::Refusal;
use crate::ssh::{ConnectionFailure, ConnectionStep};
use std::io::{Read, Write};

/// Передаёт данные между этими сторонами без напоминаний.
fn relay(far: &mut Slow, near: &mut Slow, cancellation: &Cancellation) -> Result<(), AppError> {
    carry(far, near, &WayGuard::new(cancellation), || Ok(()))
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

/// После входа отмена путь не закрывает: им пользуются и другие.
#[test]
fn a_released_way_outlives_the_request_to_stop() {
    let cancellation = Cancellation::default();
    let guard = WayGuard::new(&cancellation);
    let watching = guard.clone();
    cancellation.request();
    assert_eq!(watching.check(), Err(AppError::CANCELLED));
    guard.release();
    assert_eq!(watching.check(), Ok(()));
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

/// Вопрос о ключе промежуточного сервера доходит до интерфейса, а обычная
/// ошибка называет этот сервер.
#[test]
fn a_bastion_question_is_not_turned_into_plain_text() {
    for error in [
        AppError::unknown_key_of("gate"),
        AppError::changed_key_of("gate"),
        AppError::CANCELLED,
        AppError::VAULT_LOCKED,
    ] {
        assert_eq!(explained("gate", "web", error.clone()), error);
    }
    assert_eq!(
        explained("gate", "web", "refused".into()),
        AppError::from("Could not connect through gate: refused")
    );
}

/// Сбой на промежуточном сервере называет его, а не конечный, и помнит, к
/// какому серверу из-за него не подключились; в цепочке — к последнему.
#[test]
fn a_failure_on_a_bastion_names_the_bastion() {
    let gate = failing_profile("gate");
    let error = ConnectionFailure::new(ConnectionStep::Authentication, &gate, "denied").into();
    let relayed = explained("gate", "middle", error);
    let failure = ConnectionFailure::of(&relayed).unwrap();
    assert_eq!(failure.server, "gate");
    assert_eq!(failure.host, "gate.example.net");
    assert_eq!(failure.target.as_deref(), Some("middle"));
    assert_eq!(
        failure.message,
        "Could not connect through gate: Authentication was rejected by gate: denied"
    );
    let relayed = explained("middle", "web", relayed);
    let twice = ConnectionFailure::of(&relayed).unwrap();
    assert_eq!(twice.server, "gate");
    assert_eq!(twice.target.as_deref(), Some("web"));
    assert_eq!(AppError::from(twice.clone()).to_string(), twice.message);
}
