//! Проверки выполнения команд на тестовых серверах: код и вывод команды, пределы,
//! молчание, отмена и то, что соединение после них годится дальше.

use crate::ssh::{Cancellation, Limits, SshClient};
use crate::AppError;
use std::time::{Duration, Instant};

/// Серверы: Alpine с BusyBox и Debian.
const SERVERS: [&str; 2] = ["127.0.0.1:2221", "127.0.0.1:2222"];

/// Повторяет проверку на каждом сервере.
fn on_both(check: impl Fn(&mut SshClient)) {
    for address in SERVERS {
        check(&mut SshClient::connect_for_tests(address, "root", "servmgrbox123").unwrap());
    }
}

/// Соединение после прерванной команды отвечает, и не через её срок.
fn assert_answers(client: &mut SshClient) {
    let asked = Instant::now();
    assert_eq!(client.exec_ok("echo still here").unwrap(), "still here\n");
    assert!(asked.elapsed() < Duration::from_secs(3));
}

/// Оба потока доходят целиком и байт в байт, сколько бы их ни было, а код команды
/// остаётся её кодом.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_both_streams_arrive_whole() {
    on_both(|client| {
        let command = "head -c 5000000 /dev/zero; head -c 4000000 /dev/zero >&2; exit 3";
        let raw = client.exec_raw(command, None, Limits::default()).unwrap();
        assert_eq!((raw.stdout.len(), raw.stderr.len()), (5_000_000, 4_000_000));
        assert_eq!((raw.exit_code, raw.truncated), (3, false));
        let bytes = client
            .exec_raw(r"printf 'caf\351\000'", None, Limits::default())
            .unwrap();
        assert_eq!(bytes.stdout, b"caf\xe9\0");
        assert_eq!(
            client.exec_with_input("cat", Some(b"in")).unwrap().stdout,
            "in"
        );
    });
}

/// Закрытый заранее поток не обрывает чтение второго.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_one_stream_may_end_before_the_other() {
    on_both(|client| {
        let late = client
            .exec("exec >&-; sleep 0.5; echo late >&2; exit 4")
            .unwrap();
        assert_eq!((late.stderr.as_str(), late.exit_code), ("late\n", 4));
        let late = client.exec("exec 2>&-; sleep 0.5; echo late").unwrap();
        assert_eq!((late.stdout.as_str(), late.exit_code), ("late\n", 0));
    });
}

/// Лишнее отбрасывается с отметкой, а команда заканчивается сама.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_output_over_the_limit_is_marked() {
    on_both(|client| {
        for (command, sizes) in [
            ("head -c 3000000 /dev/zero; exit 5", (1000, 0)),
            ("head -c 3000000 /dev/zero >&2; exit 5", (0, 1000)),
        ] {
            let raw = client
                .exec_raw(
                    command,
                    None,
                    Limits {
                        output: 1000,
                        ..Limits::default()
                    },
                )
                .unwrap();
            assert_eq!((raw.stdout.len(), raw.stderr.len()), sizes);
            assert_eq!((raw.exit_code, raw.truncated), (5, true));
        }
        let whole = client.read_script("printf 12345", &[], Limits::of_output(5));
        assert_eq!(whole.unwrap(), "12345");
        let over = client.read_script("printf 123456", &[], Limits::of_output(5));
        assert!(over.unwrap_err().to_string().contains("5 byte limit"));
    });
}

/// Команда, убитая сигналом, не выглядит успешной.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_killed_command_is_an_error() {
    on_both(|client| {
        let error = client.exec("echo begun; kill -9 $$").err().unwrap();
        assert!(error.to_string().contains("signal KILL"), "{error}");
        assert_answers(client);
    });
}

/// Срок считается от последнего слова команды, а не от её начала.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_only_silence_ends_the_waiting() {
    on_both(|client| {
        let talking = "for i in 1 2 3 4 5 6; do sleep 0.5; echo $i; done";
        let said = client.exec_within(
            talking,
            Limits::of_output(1024).with_silence(Duration::from_secs(2)),
        );
        assert_eq!(said.unwrap().stdout, "1\n2\n3\n4\n5\n6\n");
        let since = Instant::now();
        let silent = client.exec_within(
            "sleep 4",
            Limits::of_output(1024).with_silence(Duration::from_secs(1)),
        );
        let error = silent.err().unwrap();
        assert!(error.to_string().contains("without output"), "{error}");
        assert!(since.elapsed() < Duration::from_secs(4));
        assert_answers(client);
    });
}

/// Отмена прерывает ожидание сразу, но не ту команду, которую нельзя оставить на
/// середине.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_stop_ends_only_what_may_be_stopped() {
    on_both(|client| {
        let cancellation = Cancellation::default();
        client.set_cancellation(cancellation.clone());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(500));
                cancellation.request();
            });
            let since = Instant::now();
            let stopped = client.exec("sleep 4").err();
            assert_eq!(stopped, Some(AppError::CANCELLED));
            assert!(since.elapsed() < Duration::from_secs(3));
        });
        let kept = client.exec_raw(
            "sleep 0.3; echo done",
            None,
            Limits {
                cancellable: false,
                ..Limits::default()
            },
        );
        assert_eq!(kept.unwrap().stdout, b"done\n");
        assert_eq!(client.exec("echo no").err(), Some(AppError::CANCELLED));
        client.clear_cancellation();
        assert_answers(client);
    });
}
