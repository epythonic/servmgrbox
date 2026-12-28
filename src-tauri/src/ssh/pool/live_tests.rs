//! Проверки пула на тестовых серверах: какие соединения видит сам сервер и сколько
//! длится их закрытие.

use super::*;
use crate::server_call::ServerCall;
use crate::ssh::cancel_operation;
use crate::ssh::live_tests::{Live, PLAIN};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Порт, с которого пришло соединение: по нему соединения отличают друг от друга.
fn source_port(client: &mut SshClient) -> Result<String, AppError> {
    let printed = client.exec_ok("echo \"$SSH_CONNECTION\"")?;
    Ok(printed
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_string())
}

/// У долгой работы своё соединение, и оба берутся из кэша повторно.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_long_work_has_a_connection_of_its_own() {
    let live = Live::new();
    let server = live.trusted_server(PLAIN);
    let screens = || {
        with_client(&ServerCall::new(&live.store, &server.id), |client, _| {
            source_port(client)
        })
    };
    let long_work = || {
        with_long_work_client(&ServerCall::new(&live.store, &server.id), |client, _| {
            source_port(client)
        })
    };

    let (first, second) = (screens().unwrap(), long_work().unwrap());
    assert!(!first.is_empty() && !second.is_empty());
    assert_ne!(first, second);
    assert_eq!(screens().unwrap(), first);
    assert_eq!(long_work().unwrap(), second);

    disconnect_server(&server.id);
    assert_ne!(screens().unwrap(), first);
    assert_ne!(long_work().unwrap(), second);
    disconnect_server(&server.id);
}

/// Пока идёт долгая команда, экран того же сервера получает ответ сразу.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_read_does_not_wait_for_long_work() {
    let live = Live::new();
    let server = live.trusted_server(PLAIN);
    std::thread::scope(|scope| {
        let long = scope.spawn(|| {
            with_long_work_client(&ServerCall::new(&live.store, &server.id), |client, _| {
                client.exec_ok("sleep 3; echo finished")
            })
        });
        std::thread::sleep(Duration::from_millis(500));
        let started = Instant::now();
        let read = with_client(&ServerCall::new(&live.store, &server.id), |client, _| {
            client.exec_ok("echo read")
        });
        assert_eq!(read.unwrap().trim(), "read");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(long.join().unwrap().unwrap().trim(), "finished");
    });
    disconnect_server(&server.id);
}

/// Отключение сервера не обрывает команду, которая уже выполняется.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_running_command_survives_a_disconnect() {
    let live = Live::new();
    let server = live.trusted_server(PLAIN);
    std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            with_client(&ServerCall::new(&live.store, &server.id), |client, _| {
                client.exec_ok("sleep 2; echo finished")
            })
        });
        std::thread::sleep(Duration::from_millis(700));
        disconnect_server(&server.id);
        assert_eq!(running.join().unwrap().unwrap().trim(), "finished");
    });
    disconnect_server(&server.id);
}

/// Экраны, которые обратились к серверу одновременно, входят на него один раз.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_screens_that_start_together_share_one_login() {
    let live = Live::new();
    let server = live.trusted_server(PLAIN);
    let ports: Vec<String> = std::thread::scope(|scope| {
        let reads = [0; 6].map(|_| {
            scope.spawn(|| {
                with_client(&ServerCall::new(&live.store, &server.id), |client, _| {
                    source_port(client)
                })
            })
        });
        reads.map(|read| read.join().unwrap().unwrap()).into()
    });
    assert!(ports.iter().all(|port| *port == ports[0]), "{ports:?}");
    disconnect_server(&server.id);
}

/// Команда, брошенная после отмены, на сервере ещё идёт, но отключения не
/// задерживает.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_an_abandoned_command_does_not_hold_the_closing() {
    let live = Live::new();
    let server = live.trusted_server(PLAIN);
    let operation = "abandoned-command";
    let work = || {
        with_client(
            &ServerCall::new(&live.store, &server.id).within(operation),
            |client, _| client.exec_ok("sleep 6"),
        )
    };
    std::thread::scope(|scope| {
        let running = scope.spawn(work);
        std::thread::sleep(Duration::from_millis(700));
        cancel_operation(operation);
        assert_eq!(running.join().unwrap(), Err(AppError::CANCELLED));
    });
    let since = Instant::now();
    disconnect_server(&server.id);
    assert!(
        since.elapsed() < Duration::from_secs(1),
        "{:?}",
        since.elapsed()
    );
}

/// Связь, которая молча пропала, узнаётся за срок проверки, а не за срок обычной
/// команды.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_link_that_went_silent_is_noticed_soon() {
    let frozen = Arc::new(AtomicBool::new(false));
    let port = crate::tunnels::live_tests::freezable_link(frozen.clone());
    let live = Live::new();
    live.write(&[live.real_line(&format!("[127.0.0.1]:{port}"), 2224, "ssh-ed25519")]);
    let server = live.server(port, None);
    let any = Cancellation::default();
    let mut client = SshClient::connect_with_cancellation(&server, &any, &live.store).unwrap();
    assert_eq!(client.answers(&any), Ok(true));
    frozen.store(true, Ordering::SeqCst);
    let since = Instant::now();
    assert_eq!(client.answers(&any), Ok(false));
    assert!(
        since.elapsed() < PROBE_PATIENCE * 2,
        "{:?}",
        since.elapsed()
    );
    let closing = Instant::now();
    client.close();
    assert!(closing.elapsed() < Duration::from_secs(1));
}

/// Чтение без человека идёт по открытому соединению и при запертом хранилище, а
/// заново подключается, только если ни о чём не придётся спрашивать.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_an_unattended_read_asks_nothing() {
    let live = Live::new();
    let server = live.trusted_server(PLAIN);
    let read = || {
        with_client_unattended(&ServerCall::new(&live.store, &server.id), |client, _| {
            source_port(client)
        })
    };
    let first = read().unwrap();
    live.store.credentials().lock();
    assert_eq!(read(), Ok(first.clone()));

    disconnect_server(&server.id);
    assert_eq!(read(), Err(AppError::NEEDS_PERSON));
    // Отказ не остаётся на месте соединения: экран узнаёт настоящую причину.
    let screen = with_client(&ServerCall::new(&live.store, &server.id), |_, _| Ok(()));
    assert_eq!(screen, Err(AppError::VAULT_LOCKED));

    live.store
        .unlock_credentials("master-password-for-tests")
        .unwrap();
    assert_ne!(read().unwrap(), first);
    disconnect_server(&server.id);

    live.write(&[]);
    assert_eq!(read(), Err(AppError::NEEDS_PERSON));
    disconnect_server(&server.id);
}
