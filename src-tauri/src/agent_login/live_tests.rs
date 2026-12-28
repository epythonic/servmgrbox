//! Вход подписью агента на настоящих серверах; запуск описан в
//! `remote_write::live_tests`. Агенты и ключи — временные: агент пользователя и
//! его `~/.ssh` тесты не трогают.
//!
//! Входы, которые должны сорваться, идут на Debian: его OpenSSH ещё не закрывает
//! адрес за неудачи (`PerSourcePenalties`), а Alpine закрывает.

use crate::app_error::Refusal;
use crate::firewall::{FirewallRuleResult, NewFirewallRule, RuleEffect, RuleProtocol};
use crate::models::{ServerDraft, ServerProfile};
use crate::server_call::ServerCall;
use crate::ssh::live_tests::Live;
use crate::ssh::{
    disconnect_server, quote_shell, with_client, with_client_unattended, Cancellation,
    ConnectionFailure, ConnectionStep, SshClient,
};
use crate::ssh_agent::tests::{list_answer, signature_answer, FakeAgent};
use crate::ssh_agent::{public_line, put, take, AgentKey};
use crate::AppError;
use ring::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::json;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Alpine с новым OpenSSH: входы, которые должны удаться.
const NEW: u16 = 2222;
/// Debian: входы, которые должны сорваться, и промежуточный сервер.
const OLD: u16 = 2225;
/// Alpine с файрволом.
const FIREWALL: u16 = 2224;
const PASSWORD: &str = "servmgrbox123";

/// Как программный агент отвечает на просьбу подписать.
const SIGN: u8 = 0;
const REFUSE: u8 = 1;
const SILENT: u8 = 2;
/// Агент заперт: ключей не показывает.
const LOCKED: u8 = 3;

/// Агент с ключом внутри теста: он умеет отказывать и молчать по команде, а
/// ключ `sk-` подписывает так, как это делает брелок.
pub(crate) struct SoftAgent {
    fake: FakeAgent,
    mode: Arc<AtomicU8>,
    line: String,
}

impl SoftAgent {
    /// Создаёт ключ этого вида и агента с ним.
    pub(crate) fn new(kind: &'static str) -> Self {
        const APPLICATION: &[u8] = b"ssh:";
        let seed: [u8; 32] = rand::random();
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
        let hardware = kind.starts_with("sk-");
        let mut blob = Vec::new();
        put(&mut blob, kind.as_bytes());
        put(&mut blob, pair.public_key().as_ref());
        if hardware {
            put(&mut blob, APPLICATION);
        }
        let mode = Arc::new(AtomicU8::new(SIGN));
        let line = public_line(&AgentKey {
            blob: blob.clone(),
            name: "soft key".to_string(),
        });
        let current = mode.clone();
        let fake = FakeAgent::new(move |request| {
            let mode = current.load(Ordering::SeqCst);
            if request.len() == 1 {
                let keys = [(blob.as_slice(), "soft key")];
                return Some(list_answer(if mode == LOCKED { &[] } else { &keys }));
            }
            match mode {
                REFUSE => return Some(vec![5]),
                SILENT => return None,
                _ => {}
            }
            let mut rest = &request[1..];
            take(&mut rest).unwrap();
            let data = take(&mut rest).unwrap();
            let mut signature = Vec::new();
            if hardware {
                // Подписываются хеш приложения, флаги, счётчик и хеш данных.
                let hash = |bytes: &[u8]| ring::digest::digest(&ring::digest::SHA256, bytes);
                let tail = [1, 0, 0, 0, 7];
                let signed = [hash(APPLICATION).as_ref(), &tail, hash(data).as_ref()].concat();
                put(&mut signature, pair.sign(&signed).as_ref());
                signature.extend_from_slice(&tail);
            } else {
                put(&mut signature, pair.sign(data).as_ref());
            }
            Some(signature_answer(kind, &signature))
        });
        Self { fake, mode, line }
    }

    /// Открытая половина ключа строкой.
    pub(crate) fn line(&self) -> &str {
        &self.line
    }

    /// Адрес агента.
    pub(crate) fn path(&self) -> String {
        self.fake.path()
    }

    /// Меняет поведение агента.
    fn set(&self, mode: u8) {
        self.mode.store(mode, Ordering::SeqCst);
    }
}

/// Настоящий `ssh-agent` с ключами, которые создал `ssh-keygen`.
struct RealAgent {
    folder: PathBuf,
    process: Child,
    lines: Vec<String>,
}

impl RealAgent {
    /// Запускает агента и отдаёт ему по ключу каждого вида.
    fn with_keys(kinds: &[&[&str]]) -> Self {
        let name = uuid::Uuid::new_v4().simple().to_string();
        let folder = std::env::temp_dir().join(format!("sbx-{}", &name[..12]));
        std::fs::create_dir(&folder).unwrap();
        let socket = folder.join("agent");
        let process = Command::new("ssh-agent")
            .arg("-D")
            .arg("-a")
            .arg(&socket)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        while !socket.exists() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut agent = Self {
            folder,
            process,
            lines: Vec::new(),
        };
        for (index, kind) in kinds.iter().enumerate() {
            let path = agent.folder.join(format!("key{index}"));
            let made = Command::new("ssh-keygen")
                .args(["-q", "-N", "", "-C", "real key", "-t"])
                .args(*kind)
                .arg("-f")
                .arg(&path)
                .status();
            assert!(made.unwrap().success());
            let added = Command::new("ssh-add")
                .arg("-q")
                .arg(&path)
                .env("SSH_AUTH_SOCK", &socket)
                .status();
            assert!(added.unwrap().success());
            let line = std::fs::read_to_string(path.with_extension("pub")).unwrap();
            agent.lines.push(line.trim_end().to_string());
        }
        agent
    }

    /// Адрес для поля сервера.
    fn path(&self) -> String {
        self.folder.join("agent").to_string_lossy().into_owned()
    }
}

impl Drop for RealAgent {
    /// Останавливает только своего агента и удаляет ключи.
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Учётная запись тестового сервера, которую пускают эти ключи; исчезает вместе
/// со значением.
struct Account {
    port: u16,
    name: String,
}

/// Очередь на изменение учётных записей: `adduser` и `deluser` из BusyBox
/// переписывают `/etc/passwd` без замка и, запущенные вместе, теряют чужие строки.
static CHANGING: Mutex<()> = Mutex::new(());

impl Account {
    /// Создаёт запись с этими строками в `authorized_keys`.
    fn new(port: u16, lines: &[String]) -> Self {
        let name = format!("sbxa{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let keys = quote_shell(&lines.join("\n"));
        let _turn = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
        root(port)
            .exec_ok(&format!(
                "(adduser -D {name} 2>/dev/null || useradd -m -s /bin/sh {name}) && echo {name}:{PASSWORD} | chpasswd 2>/dev/null && mkdir -p /home/{name}/.ssh && printf '%s\\n' {keys} > /home/{name}/.ssh/authorized_keys && chown -R {name} /home/{name}/.ssh && chmod 700 /home/{name}/.ssh"
            ))
            .unwrap();
        Self { port, name }
    }
}

impl Drop for Account {
    fn drop(&mut self) {
        let name = &self.name;
        let _turn = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = root(self.port).exec(&format!(
            "pkill -KILL -u {name}; sleep 0.2; deluser --remove-home {name} 2>/dev/null || userdel -r {name}"
        ));
    }
}

/// Соединение root по паролю.
fn root(port: u16) -> SshClient {
    SshClient::connect_for_tests(&format!("127.0.0.1:{port}"), "root", PASSWORD)
        .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up")
}

/// Черновик сервера с входом через агента.
fn draft(port: u16, user: &str, line: &str, agent: &str) -> ServerDraft {
    crate::storage::tests::server(json!({
        "name": format!("agent {port}"), "host": "127.0.0.1", "port": port, "username": user,
        "authMethod": "agent", "agentKey": line, "agentPath": agent,
    }))
}

/// Сохраняет такой сервер; ключ хоста уже известен.
fn server(live: &Live, port: u16, user: &str, line: &str, agent: &str) -> ServerProfile {
    live.write(&[live.real_line(&format!("[127.0.0.1]:{port}"), port, "ssh-ed25519")]);
    crate::storage::tests::save(&live.store, &draft(port, user, line, agent))
}

/// Кем вошло приложение на этот сервер.
fn who(live: &Live, profile: &ServerProfile) -> String {
    let mut client =
        SshClient::connect_with_cancellation(profile, &Cancellation::default(), &live.store)
            .unwrap();
    client.exec_ok("id -un").unwrap().trim().to_string()
}

/// Шаг, на котором сорвалось подключение, и его подробность.
fn failed(live: &Live, profile: &ServerProfile) -> (ConnectionStep, String) {
    let error =
        SshClient::connect_with_cancellation(profile, &Cancellation::default(), &live.store)
            .err()
            .expect("the login was expected to fail");
    let failure = ConnectionFailure::of(&error).unwrap_or_else(|| panic!("{error}"));
    (failure.step, failure.detail.clone())
}

/// Настоящий агент подписывает вход каждым видом ключа, а хранилище паролей при
/// этом заперто.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_real_agent_signs_with_every_kind_of_key() {
    let agent = RealAgent::with_keys(&[&["ed25519"], &["ecdsa"], &["rsa", "-b", "3072"]]);
    let account = Account::new(NEW, &agent.lines);
    let live = Live::new();
    live.store.credentials().lock();
    for line in &agent.lines {
        let profile = server(&live, NEW, &account.name, line, &agent.path());
        assert_eq!(who(&live, &profile), account.name, "{line}");
    }
}

/// Пока соединение живо, проверка без человека идёт по нему, а заново к серверу с
/// агентом она не подключается: агент мог бы показать своё окно.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_an_unattended_read_never_asks_the_agent() {
    let agent = RealAgent::with_keys(&[&["ed25519"]]);
    let account = Account::new(NEW, &agent.lines);
    let live = Live::new();
    let profile = server(&live, NEW, &account.name, &agent.lines[0], &agent.path());
    let call = ServerCall::new(&live.store, &profile.id);
    let read = || with_client_unattended(&call, |client, _| client.exec_ok("id -un"));
    assert_eq!(read(), Err(AppError::NEEDS_PERSON));
    let screen = with_client(&call, |client, _| client.exec_ok("id -un"));
    assert_eq!(screen.unwrap().trim(), account.name);
    assert_eq!(read().unwrap().trim(), account.name);
    disconnect_server(&profile.id);
    assert_eq!(read(), Err(AppError::NEEDS_PERSON));
}

/// Подпись FIDO доходит до сервера вместе с флагами и счётчиком.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_fido_key_logs_in() {
    let agent = SoftAgent::new("sk-ssh-ed25519@openssh.com");
    let account = Account::new(NEW, std::slice::from_ref(&agent.line));
    let live = Live::new();
    let profile = server(&live, NEW, &account.name, &agent.line, &agent.fake.path());
    assert_eq!(who(&live, &profile), account.name);
}

/// Отказ агента и отказ сервера — разные причины, и подпись просят один раз.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_refusal_of_the_agent_is_not_a_rejected_login() {
    let agent = SoftAgent::new("ssh-ed25519");
    let account = Account::new(OLD, std::slice::from_ref(&agent.line));
    let live = Live::new();
    let profile = server(&live, OLD, &account.name, &agent.line, &agent.fake.path());
    agent.set(REFUSE);
    let refused =
        with_client(&ServerCall::new(&live.store, &profile.id), |_, _| Ok(())).unwrap_err();
    assert_eq!(
        ConnectionFailure::of(&refused).unwrap().step,
        ConnectionStep::AgentRefused
    );
    assert_eq!(agent.fake.signatures_asked(), 1);
    agent.set(LOCKED);
    assert_eq!(failed(&live, &profile).0, ConnectionStep::AgentKeyMissing);

    // Ключа, которого сервер не знает, агенту подписывать не дают.
    let stranger = SoftAgent::new("ssh-ed25519");
    let unknown = server(
        &live,
        OLD,
        &account.name,
        &stranger.line,
        &stranger.fake.path(),
    );
    assert_eq!(failed(&live, &unknown).0, ConnectionStep::Authentication);
    assert_eq!(stranger.fake.signatures_asked(), 0);
}

/// Ожидание агента прерывается отменой, а другой сервер всё это время отвечает.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_waiting_for_the_agent_can_be_cancelled() {
    let agent = SoftAgent::new("ssh-ed25519");
    let account = Account::new(OLD, std::slice::from_ref(&agent.line));
    let live = Live::new();
    agent.set(SILENT);
    let profile = server(&live, OLD, &account.name, &agent.line, &agent.fake.path());
    let cancellation = Cancellation::default();
    let (asked, store) = (cancellation.clone(), live.store.clone());
    let waiting = std::thread::spawn(move || {
        SshClient::connect_with_cancellation(&profile, &asked, &store).map(|_| ())
    });
    let started = Instant::now();
    while agent.fake.signatures_asked() == 0 && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let other = Live::new();
    let neighbour = other.trusted_server(NEW);
    let answer = with_client(
        &ServerCall::new(&other.store, &neighbour.id),
        |client, _| client.exec_ok("echo free"),
    );
    assert_eq!(answer.unwrap().trim(), "free");
    assert!(!waiting.is_finished());
    cancellation.request();
    let cancelled = Instant::now();
    assert_eq!(waiting.join().unwrap(), Err(AppError::CANCELLED));
    assert!(cancelled.elapsed() < Duration::from_secs(2));
}

/// При проверке изменения молчащего агента ждут меньше обычного.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_check_waits_less_for_the_agent() {
    let agent = SoftAgent::new("ssh-ed25519");
    let account = Account::new(OLD, std::slice::from_ref(&agent.line));
    let live = Live::new();
    let profile = server(&live, OLD, &account.name, &agent.line, &agent.fake.path());
    let open =
        SshClient::connect_with_cancellation(&profile, &Cancellation::default(), &live.store)
            .unwrap();
    agent.set(SILENT);
    let started = Instant::now();
    let error = open.connect_again(&profile, &live.store).err().unwrap();
    assert_eq!(
        ConnectionFailure::of(&error).unwrap().step,
        ConnectionStep::AgentSilent
    );
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_secs(24) && waited < Duration::from_secs(35),
        "{waited:?}"
    );
}

/// Промежуточный сервер через агента, конечный по паролю.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_jump_host_is_entered_with_the_agent() {
    let agent = SoftAgent::new("ssh-ed25519");
    let account = Account::new(OLD, std::slice::from_ref(&agent.line));
    let live = Live::new();
    live.write(&[
        live.real_line(&format!("[127.0.0.1]:{OLD}"), OLD, "ssh-ed25519"),
        live.real_line("127.0.0.1", OLD, "ssh-ed25519"),
    ]);
    let gate = crate::storage::tests::save(
        &live.store,
        &draft(OLD, &account.name, &agent.line, &agent.fake.path()),
    );
    let inner = crate::storage::tests::save(
        &live.store,
        &crate::storage::tests::server(json!({
            "name": "inner", "host": "127.0.0.1", "port": 22, "username": "root",
            "password": PASSWORD, "jumpHostId": gate.id,
        })),
    );
    assert_eq!(who(&live, &inner), "root");
    agent.set(LOCKED);
    let error = SshClient::connect_with_cancellation(&inner, &Cancellation::default(), &live.store)
        .err()
        .unwrap();
    let failure = ConnectionFailure::of(&error).unwrap();
    assert_eq!(failure.step, ConnectionStep::AgentKeyMissing);
    assert_eq!(failure.server, gate.name);
    assert_eq!(failure.target.as_deref(), Some("inner"));
}

/// Без агента запрет в файрволе не начинается, а без его подписи отменяется, и
/// второй раз агента не спрашивают.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_firewall_change_needs_the_agent() {
    let _turn = crate::remote_write::live_tests::firewall_server_turn();
    let agent = SoftAgent::new("ssh-ed25519");
    let _key = RootKey::new(&agent.line);
    let live = Live::new();
    let profile = server(&live, FIREWALL, "root", &agent.line, &agent.fake.path());
    let sh = |command: &str| {
        with_client(&ServerCall::new(&live.store, &profile.id), |client, _| {
            client.exec_ok(command)
        })
        .unwrap()
    };
    sh("ufw --force reset >/dev/null 2>&1; ufw allow 22/tcp >/dev/null && ufw --force enable >/dev/null");
    let change = |effect, port| {
        let rule = NewFirewallRule {
            effect,
            port,
            protocol: RuleProtocol::Tcp,
            source: None,
        };
        crate::firewall::add_rule(&ServerCall::new(&live.store, &profile.id), &rule, false)
    };
    assert!(change(RuleEffect::Deny, 8081).is_ok());
    let kept = sh("ufw status");
    assert!(kept.contains("8081/tcp"), "{kept}");

    agent.set(LOCKED);
    let locked = change(RuleEffect::Deny, 8082).unwrap_err();
    assert_eq!(
        ConnectionFailure::of(&locked)
            .unwrap_or_else(|| panic!("{locked}"))
            .step,
        ConnectionStep::AgentKeyMissing
    );
    agent.set(REFUSE);
    let before = agent.fake.signatures_asked();
    let refused = change(RuleEffect::Deny, 8083).unwrap();
    assert!(
        matches!(&refused, FirewallRuleResult::RolledBack { reason, .. } if reason.contains("did not sign")),
        "{refused:?}"
    );
    assert_eq!(agent.fake.signatures_asked(), before + 1);
    assert_eq!(sh("ufw status"), kept);
    sh("ufw --force reset >/dev/null 2>&1");
}

/// Ключ root на сервере с файрволом; строка исчезает вместе со значением.
struct RootKey(String);

impl RootKey {
    /// Дописывает строку в файл ключей.
    fn new(line: &str) -> Self {
        root(FIREWALL)
            .exec_ok(&format!(
                "mkdir -p /root/.ssh && chmod 700 /root/.ssh && printf '%s\\n' {} >> /root/.ssh/authorized_keys && chmod 600 /root/.ssh/authorized_keys",
                quote_shell(line)
            ))
            .unwrap();
        Self(line.to_string())
    }
}

impl Drop for RootKey {
    fn drop(&mut self) {
        let _ = root(FIREWALL).exec(&format!(
            "sed -i '\\|{}|d' /root/.ssh/authorized_keys",
            self.0.split(' ').nth(1).unwrap_or("nothing")
        ));
    }
}
