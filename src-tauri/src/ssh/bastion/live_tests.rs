//! Проверки прохода через промежуточный сервер на тестовых серверах.

use crate::models::ServerProfile;
use crate::remote_write::live_tests::firewall_server_turn;
use crate::server_call::ServerCall;
use crate::ssh::live_tests::Live;
use crate::ssh::{
    cancel_operation, disconnect_server, with_command_client, Cancellation, Limits, LiveStep,
    SshClient,
};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

/// Серверы, которые пропускают дальше: Debian и Alpine.
const GATES: [u16; 2] = [2225, 2224];

/// Цель, до которой идут через сервер на порту `gate`: это он же, на своём
/// порту 22.
fn behind(live: &Live, gate: u16) -> ServerProfile {
    let through = live.server(gate, None);
    live.write(&[
        live.real_line(&format!("[127.0.0.1]:{gate}"), gate, "ssh-ed25519"),
        live.real_line("127.0.0.1", gate, "ssh-ed25519"),
    ]);
    live.server(22, Some(&through.id))
}

/// Подключается к цели через промежуточный сервер.
fn connect(live: &Live, target: &ServerProfile) -> SshClient {
    SshClient::connect_with_cancellation(target, &Cancellation::default(), &live.store).unwrap()
}

/// Данные, в которых заметна и потеря, и перестановка куска.
fn data(size: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut bytes = Vec::with_capacity(size + 8);
    while bytes.len() < size {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(size);
    bytes
}

/// Данные, которых намного больше любого буфера на пути, доходят в обе стороны
/// целиком и в своём порядке.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_large_data_passes_through_a_bastion_both_ways() {
    let _turn = firewall_server_turn();
    for gate in GATES {
        let live = Live::new();
        let target = behind(&live, gate);
        let mut client = connect(&live, &target);
        let sent = data(6_000_000);
        let file = format!("/tmp/sbx-bastion-{}", uuid::Uuid::new_v4());
        let stored = client
            .exec_with_input(&format!("cat > {file} && sha256sum < {file}"), Some(&sent))
            .unwrap();
        let sum: String = Sha256::digest(&sent)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert!(stored.stdout.starts_with(&sum), "{}", stored.stdout);
        let command = format!("cat {file}; rm {file}");
        let back = client.exec_raw(&command, None, Limits::default()).unwrap();
        assert!(back.stdout == sent, "{} bytes came back", back.stdout.len());
    }
}

/// Держит ли промежуточный сервер соединение с целью, которое он открыл со своего
/// порта `port`. У брошенного соединения в таблице ядра нет владельца.
fn is_held(client: &mut SshClient, port: u16) -> bool {
    let table = client.exec_ok("cat /proc/net/tcp").unwrap();
    let own = format!(":{port:04X}");
    table.lines().any(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        words.len() > 9 && words[1].ends_with(&own) && words[9] != "0"
    })
}

/// Закрытое соединение отпускает промежуточный сервер, даже если цель зависла и
/// закрытия не подтверждает.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_silent_target_does_not_hold_the_bastion() {
    let live = Live::new();
    let target = behind(&live, GATES[0]);
    let gate = live
        .store
        .get_server(target.jump_host_id.as_ref().unwrap())
        .unwrap();
    let mut watcher = connect(&live, &gate);
    let mut client = connect(&live, &target);
    let told = client.exec_ok("echo $PPID $SSH_CONNECTION").unwrap();
    let words: Vec<&str> = told.split_whitespace().collect();
    let (server, port) = (words[0], words[2].parse().unwrap());
    assert!(is_held(&mut watcher, port));
    watcher.exec_ok(&format!("kill -STOP {server}")).unwrap();
    let closing = std::thread::spawn(move || drop(client));
    let since = Instant::now();
    let mut held = true;
    while held && since.elapsed() < Duration::from_secs(12) {
        std::thread::sleep(Duration::from_millis(200));
        held = is_held(&mut watcher, port);
    }
    watcher.exec_ok(&format!("kill -CONT {server}")).unwrap();
    closing.join().unwrap();
    assert!(!held, "the bastion is still held");
}

/// Отменённая работа не рвёт соединение через промежуточный сервер: команда успевает
/// услышать «стоп», а соединением пользуется следующая.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_cancelled_work_keeps_the_way_through_the_bastion() {
    let live = Live::new();
    let target = behind(&live, GATES[0]);
    let operation = "cancelled-behind-a-bastion";
    let port = |client: &mut SshClient| client.exec_ok("echo $SSH_CONNECTION");
    let heard = std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            with_command_client(
                &ServerCall::new(&live.store, &target.id).within(operation),
                |client, _| {
                    let before = port(client);
                    let cancellation = client.cancellation_token();
                    let channel = client.open_channel()?;
                    let (mut said, mut is_asked) = (Vec::new(), false);
                    let command = "read word; echo heard $word";
                    client.exec_live(channel, command, b"", |output, _| {
                        said.extend_from_slice(output);
                        if cancellation.is_requested() && !is_asked {
                            is_asked = true;
                            return LiveStep::Send(b"stop\n");
                        }
                        LiveStep::Wait
                    })?;
                    client.mark_committed();
                    Ok((before?, String::from_utf8_lossy(&said).into_owned()))
                },
            )
        });
        std::thread::sleep(Duration::from_millis(1500));
        cancel_operation(operation);
        running.join().unwrap()
    });
    let (before, said) = heard.unwrap();
    assert_eq!(said, "heard stop\n");
    let after = with_command_client(&ServerCall::new(&live.store, &target.id), |client, _| {
        port(client)
    });
    assert_eq!(after.unwrap(), before);
    disconnect_server(&target.id);
}
