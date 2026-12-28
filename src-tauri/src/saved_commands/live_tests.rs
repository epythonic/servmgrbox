//! Сохранённые команды на настоящем sshd; серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::app_error::Refusal;
use crate::remote_write::live_tests::{firewall_server_turn, sh};
use crate::server_call::ServerCall;
use crate::ssh::live_tests::{fw_server, systemd_server, Live};
use crate::ssh::{cancel_operation, with_long_work_client};
use crate::sudo::live_tests::root_client;
use crate::tunnels::live_tests::{middleman, CUT, SILENT};
use std::sync::Mutex;
use std::thread;

/// Выполняет команду без операции и без событий.
fn simply(live: &Live, id: &str, text: &str) -> CommandRun {
    run(&ServerCall::new(&live.store, id), text, false, &|_| {}).unwrap()
}

/// Код завершения команды, которая закончилась сама.
fn code(run: &CommandRun) -> i32 {
    match run.outcome {
        CommandOutcome::Finished { exit_code, .. } => exit_code,
        ref other => panic!("the command has not finished: {other:?}"),
    }
}

/// Профиль пользователя `sbx-alpine-fw` с этим паролем sudo.
fn sudo_user(live: &Live, user: &str, sudo_password: &str) -> String {
    let server = live.trusted_server(2224);
    let draft = crate::storage::tests::server(serde_json::json!({
        "id": server.id, "name": user, "host": "127.0.0.1", "username": user, "port": 2224,
        "password": "servmgrbox123", "sudoPassword": sudo_password,
    }));
    crate::storage::tests::save(&live.store, &draft).id
}

/// Причина, по которой команда не запускалась.
fn refusal(live: &Live, id: &str, text: &str) -> CommandReason {
    let error = run(&ServerCall::new(&live.store, id), text, true, &|_| {}).unwrap_err();
    CommandFailure::of(&error)
        .unwrap_or_else(|| panic!("{error}"))
        .reason
}

/// Вывод, код, порядок строк, фон и отсутствие ввода — на обеих системах.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_command_ends_with_its_output_and_code() {
    let _turn = firewall_server_turn();
    let check = |live: &Live, id: &str| {
        let mixed = simply(
            live,
            id,
            "echo one; echo two >&2\nprintf 'three \"%s\"\\n' \"it's\"; exit 7",
        );
        assert_eq!(mixed.output, "one\ntwo\nthree \"it's\"\n");
        assert_eq!(code(&mixed), 7);
        let killed = simply(live, id, "echo before; kill -9 $$");
        assert_eq!((killed.output.as_str(), code(&killed)), ("before\n", 137));
        let large = simply(live, id, "seq 1 400000");
        assert!(large.output.ends_with("\n400000\n") && large.dropped > 0);
        let since = Instant::now();
        let background = simply(live, id, "sleep 7 & echo started; cat");
        assert!(
            since.elapsed() < Duration::from_secs(4),
            "{:?}",
            since.elapsed()
        );
        assert_eq!(
            background.outcome,
            CommandOutcome::Finished {
                exit_code: 0,
                background: 1
            }
        );
    };
    let (alpine, id) = fw_server();
    check(&alpine, &id);
    let (debian, id, _systemd) = systemd_server();
    check(&debian, &id);
}

/// Оболочка входа csh получает текст со своим синтаксисом и переводами строк.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_csh_user_writes_csh() {
    let _turn = firewall_server_turn();
    let live = Live::new();
    let id = sudo_user(&live, "cshuser", "servmgrbox123");
    let run = simply(&live, &id, "set x = 'a b'\necho \"$x\"\nexit 3");
    assert_eq!((run.output.as_str(), code(&run)), ("a b\n", 3));
}

/// Вывод приходит, пока команда ещё работает, а молчание её не обрывает: здесь
/// оно дольше и прежнего срока в 35 секунд, и срока потери связи.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_output_comes_early_and_silence_is_allowed() {
    let _turn = firewall_server_turn();
    let (live, id) = fw_server();
    let since = Instant::now();
    let first = Mutex::new(None);
    let run = run(
        &ServerCall::new(&live.store, &id).within("live-early"),
        "echo first; sleep 52; echo last",
        false,
        &|event| {
            assert_eq!(event.operation_id, "live-early");
            first
                .lock()
                .unwrap()
                .get_or_insert((event.text, since.elapsed()));
        },
    )
    .unwrap();
    let (text, at) = first.lock().unwrap().take().unwrap();
    assert_eq!(text, "first\n");
    assert!(at < Duration::from_secs(5), "{at:?}");
    assert_eq!((run.output.as_str(), code(&run)), ("first\nlast\n", 0));
}

/// Отмена снимает все процессы команды, в том числе глухие к просьбе и
/// запущенные через sudo; напечатанное остаётся.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_cancelled_command_leaves_no_processes() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let live = Live::new();
    let id = sudo_user(&live, "fwadmin", "");
    for (number, text) in [
        "echo begun; sleep 411 & sleep 411",
        "trap '' TERM; echo begun; sleep 412; sleep 412",
        "echo begun; sudo sleep 413; echo after",
    ]
    .iter()
    .enumerate()
    {
        let operation = format!("live-cancel-{number}");
        let stopped = thread::scope(|scope| {
            let running = scope.spawn(|| {
                run(
                    &ServerCall::new(&live.store, &id).within(&operation),
                    text,
                    false,
                    &|_| {},
                )
            });
            thread::sleep(Duration::from_millis(1500));
            cancel_operation(&operation);
            running.join().unwrap().unwrap()
        });
        assert_eq!(
            stopped.outcome,
            CommandOutcome::Stopped { remains: false },
            "{text}"
        );
        assert!(stopped.output.starts_with("begun\n"), "{}", stopped.output);
        assert_eq!(
            sh(&mut root, "ps | grep -c '[s]leep 41[123]' || true").trim(),
            "0",
            "{text}"
        );
    }
    // Отменённая до начала команда на сервер не уходит.
    cancel_operation("live-cancel-early");
    let error = run(
        &ServerCall::new(&live.store, &id).within("live-cancel-early"),
        "touch /tmp/live-early",
        false,
        &|_| {},
    )
    .unwrap_err();
    assert!(error.is_cancelled());
    assert_eq!(
        sh(&mut root, "ls /tmp/live-early 2>/dev/null || echo none").trim(),
        "none"
    );
}

/// Связь оборвалась или замолчала: исход неизвестен, а команда доходит до конца
/// и запускалась один раз.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_lost_connection_leaves_the_outcome_unknown() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    sh(&mut root, ": > /tmp/live-lost");
    for (mood, limit) in [(CUT, 5), (SILENT, 65)] {
        let wire = middleman(2224);
        let live = Live::new();
        let server = live.trusted_server(wire.port);
        let lost = thread::scope(|scope| {
            let running = scope.spawn(|| {
                run(
                    &ServerCall::new(&live.store, &server.id),
                    "echo begun; sleep 3; echo printed; echo ran >> /tmp/live-lost",
                    false,
                    &|_| {},
                )
            });
            thread::sleep(Duration::from_millis(1500));
            let since = Instant::now();
            wire.set(mood);
            let lost = running.join().unwrap().unwrap();
            println!("mood {mood}: noticed in {:?}", since.elapsed());
            assert!(since.elapsed() < Duration::from_secs(limit));
            lost
        });
        assert_eq!(lost.outcome, CommandOutcome::Unknown);
        assert_eq!(lost.output, "begun\n");
    }
    thread::sleep(Duration::from_secs(3));
    assert_eq!(sh(&mut root, "cat /tmp/live-lost").trim(), "ran\nran");
}

/// Root получается каждым способом, пароль команде не достаётся, а без прав
/// команда не запускается.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_command_runs_as_root() {
    let _turn = firewall_server_turn();
    let live = Live::new();
    let text = "id -u; cat; env | grep -c servmgrbox123; echo $0";
    for (user, password) in [("root", ""), ("fwadmin", ""), ("fwpass", "servmgrbox123")] {
        let id = sudo_user(&live, user, password);
        let run = run(&ServerCall::new(&live.store, &id), text, true, &|_| {}).unwrap();
        assert!(run.output.starts_with("0\n0\n"), "{user}: {}", run.output);
        assert_eq!(code(&run), 0, "{user}");
    }
    // Остановка работает и от root.
    let id = sudo_user(&live, "fwpass", "servmgrbox123");
    let stopped = thread::scope(|scope| {
        let running = scope.spawn(|| {
            run(
                &ServerCall::new(&live.store, &id).within("live-root"),
                "sleep 414",
                true,
                &|_| {},
            )
        });
        thread::sleep(Duration::from_millis(2500));
        cancel_operation("live-root");
        running.join().unwrap().unwrap()
    });
    assert_eq!(stopped.outcome, CommandOutcome::Stopped { remains: false });
    let wrong = sudo_user(&live, "fwpass", "not-it");
    assert_eq!(
        refusal(&live, &wrong, "touch /tmp/live-root"),
        CommandReason::PasswordRejected
    );
    let none = Live::new();
    let id = sudo_user(&none, "fwpass", "");
    assert_eq!(
        refusal(&none, &id, "touch /tmp/live-root"),
        CommandReason::PasswordMissing
    );
    let mut root = root_client();
    assert_eq!(
        sh(&mut root, "ls /tmp/live-root 2>/dev/null || echo none").trim(),
        "none"
    );
}

/// Список процессов показан целиком: в нём есть и сама обёртка, но её метка в
/// нём не видна. То же от root через sudo.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_list_of_processes_is_whole() {
    let _turn = firewall_server_turn();
    let live = Live::new();
    let id = sudo_user(&live, "fwpass", "servmgrbox123");
    let text = "ps -o pid,args; echo last";
    for as_root in [false, true] {
        let run = run(&ServerCall::new(&live.store, &id), text, as_root, &|_| {}).unwrap();
        assert!(run.output.contains("dd bs=1"), "{}", run.output);
        assert!(run.output.ends_with("\nlast\n"), "{}", run.output);
    }
}

/// Команда без конца не держит остальную долгую работу того же сервера.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_an_endless_command_does_not_hold_other_work() {
    let _turn = firewall_server_turn();
    let (live, id) = fw_server();
    thread::scope(|scope| {
        let endless = scope.spawn(|| simply(&live, &id, "sleep 8"));
        thread::sleep(Duration::from_secs(2));
        let since = Instant::now();
        with_long_work_client(&ServerCall::new(&live.store, &id), |_, _| Ok(())).unwrap();
        assert!(
            since.elapsed() < Duration::from_secs(4),
            "{:?}",
            since.elapsed()
        );
        assert!(!endless.is_finished());
        assert_eq!(code(&endless.join().unwrap()), 0);
    });
}

/// Команду от root для терминала разбирает и csh, хотя строк в ней несколько.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_csh_takes_the_command_for_a_terminal() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    let command = for_terminal("echo \"it's one\"\necho two", true).unwrap();
    let answer = sh(&mut root, &format!("tcsh -c {}", quote_shell(&command)));
    assert_eq!(answer.trim(), "it's one\ntwo");
}
