//! Проверка ключей на настоящих серверах; запуск описан в
//! `remote_write::live_tests`. Файл ключей — временный, настоящий
//! `~/.ssh/known_hosts` тесты не открывают.

use super::connect::route_of;
use super::failure::LoginKind;
use super::*;
use crate::app_error::{ChangedHostKey, Refusal, UnknownHostKey};
use crate::dial::was_rejected_recently;
use crate::known_hosts::fingerprint;
use crate::known_hosts::tests::{key, line};
use crate::models::{AuthMethod, ServerProfile};
use crate::remote_write::live_tests::firewall_server_turn;
use crate::server_call::ServerCall;
use crate::storage::Store;
use serde_json::json;
use ssh2::MethodType;
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

/// Порт сервера, у которого есть ключи всех типов.
pub(crate) const PLAIN: u16 = 2221;
/// Порт сервера, у которого есть ещё и сертификат хоста.
const WITH_CERTIFICATE: u16 = 2224;
/// Порт сервера для входов, которые должны быть отклонены. OpenSSH
/// штрафует адрес за каждый отклонённый вход (`PerSourcePenalties`,
/// пять секунд) и с пятнадцати секунд штрафа перестаёт принимать от него
/// соединения. Поэтому таких входов здесь не больше двух на весь прогон, и
/// идут они не на тот сервер, с которым работает большинство тестов.
const REJECTING: u16 = 2223;

/// Хранилище с временным файлом ключей.
pub(crate) struct Live {
    pub store: Store,
    dir: PathBuf,
    known_hosts: PathBuf,
}

/// Очередь к `sbx-debian-systemd`: тесты меняют на нём службы и пакеты.
static SYSTEMD_SERVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Сервер с systemd, APT и журналом: хранилище, идентификатор профиля и
/// очередь. Упавший тест очередь не ломает.
pub(crate) fn systemd_server() -> (Live, String, std::sync::MutexGuard<'static, ()>) {
    let turn = SYSTEMD_SERVER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let live = Live::new();
    let server = live.trusted_server(2225);
    (live, server.id, turn)
}

/// Очередь к `sbx-docker`: тесты создают на нём контейнеры и удаляют их.
static DOCKER_SERVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Сервер с настоящим Docker, чистый от прошлых тестов. `None` — сервера нет:
/// он запускается отдельной командой, потому что требует `--privileged`.
pub(crate) fn docker_server() -> Option<(Live, String, std::sync::MutexGuard<'static, ()>)> {
    if TcpStream::connect(("127.0.0.1", 2226)).is_err() {
        eprintln!("SKIPPED: start sbx-docker with ./scripts/alpine-ssh-test-servers.sh up-docker");
        return None;
    }
    let turn = DOCKER_SERVER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let live = Live::new();
    let server = live.trusted_server(2226);
    with_client(&ServerCall::new(&live.store, &server.id), |client, _| {
        client.exec_ok(
            "docker ps -aq | xargs -r docker rm -f; docker volume ls -q | xargs -r docker volume rm; docker network prune -f; docker image ls --format '{{.Repository}}:{{.Tag}}' | grep -v '^alpine:3$' | xargs -r docker image rm; true",
        )
    })
    .unwrap();
    Some((live, server.id, turn))
}

/// Очередь к `sbx-debian-firewalld`: тесты запускают на нём firewalld и
/// меняют его правила.
static FIREWALLD_SERVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Сервер с firewalld. `None` — сервера нет: ему нужен Docker, который
/// умеет запускать systemd в контейнере.
pub(crate) fn firewalld_server() -> Option<(Live, String, std::sync::MutexGuard<'static, ()>)> {
    if TcpStream::connect(("127.0.0.1", 2227)).is_err() {
        eprintln!(
            "SKIPPED: start sbx-debian-firewalld with ./scripts/alpine-ssh-test-servers.sh up-firewalld"
        );
        return None;
    }
    let turn = FIREWALLD_SERVER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    forget_connections(2227);
    let live = Live::new();
    let server = live.trusted_server(2227);
    Some((live, server.id, turn))
}

/// Очередь к `sbx-debian-logind`: тесты назначают на нём перезагрузку и
/// перезагружают его.
static LOGIND_SERVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Сервер, который держит срок перезагрузки и возвращается после неё; план
/// прошлых тестов снят. `None` — сервера нет: ему нужен Docker, который умеет
/// запускать systemd в контейнере.
pub(crate) fn logind_server() -> Option<(Live, String, std::sync::MutexGuard<'static, ()>)> {
    if TcpStream::connect(("127.0.0.1", 2228)).is_err() {
        eprintln!(
            "SKIPPED: start sbx-debian-logind with ./scripts/alpine-ssh-test-servers.sh up-logind"
        );
        return None;
    }
    let turn = LOGIND_SERVER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let live = Live::new();
    let server = live.trusted_server(2228);
    with_client(&ServerCall::new(&live.store, &server.id), |client, _| {
        client.exec_ok("shutdown -c 2>&1; systemctl enable ssh.service 2>&1; rm -f /etc/ssh/sshd_config.d/zz-broken.conf")
    })
    .unwrap();
    Some((live, server.id, turn))
}

/// Ставит на сервер `program` перед настоящей (`real`) подставную: на словах
/// `words` она отмечает начало и ждёт две секунды. Дождавшись отметки,
/// отменяет операцию: отмена приходит точно посреди изменения. Подставную
/// убирает сама, ещё до конца паузы: оболочка её уже прочла.
pub(crate) fn cancel_in_the_middle(
    address: &str,
    program: &str,
    real: &str,
    words: &str,
    operation: &'static str,
) -> thread::JoinHandle<()> {
    let mut client = SshClient::connect_for_tests(address, "root", "servmgrbox123").unwrap();
    let text = format!(
        "#!/bin/sh\ncase \"$*\" in {words}) touch /tmp/sbx-middle; sleep 2 ;; esac\nexec {} \"$@\"",
        quote_shell(real)
    );
    let program = quote_shell(program);
    client
        .exec_ok(&format!(
            "rm -f /tmp/sbx-middle; printf '%s\\n' {} > {program} && chmod 755 {program}",
            quote_shell(&text)
        ))
        .unwrap();
    thread::spawn(move || {
        let seen = client.exec_ok(
            "for i in $(seq 1 300); do if [ -e /tmp/sbx-middle ]; then exit 0; fi; sleep 0.1; done; exit 1",
        );
        cancel_operation(operation);
        client
            .exec_ok(&format!("rm -f /tmp/sbx-middle {program}"))
            .unwrap();
        seen.expect("the change has never begun");
    })
}

/// Очищает таблицу соединений тестового сервера с файрволом. Тесты включают
/// и выключают его сотни раз, и ядро копит записи о закрытых соединениях:
/// одни пропускают новое соединение сквозь закрытый порт, другие вешают и
/// разрешённое. Сервер, который не пускает, оставил упавший тест; дальше об
/// этом скажет сам следующий.
pub(crate) fn forget_connections(port: u16) {
    let address = format!("127.0.0.1:{port}");
    if let Ok(mut client) = SshClient::connect_for_tests(&address, "root", "servmgrbox123") {
        client.exec_ok("conntrack -F 2>/dev/null").expect(
            "conntrack is missing: start the test servers again with ./scripts/alpine-ssh-test-servers.sh up",
        );
    }
}

/// Хранилище с профилем `sbx-alpine-fw` и его идентификатор.
pub(crate) fn fw_server() -> (Live, String) {
    let live = Live::new();
    let server = live.trusted_server(2224);
    (live, server.id)
}

/// Тот же `sbx-alpine-fw` по адресу контейнера `address`, но через
/// промежуточный `sbx-debian-systemd`: для сервера это другой клиент, чем
/// у остальных тестов, и общий счёт соединений им не мешает.
pub(crate) fn fw_server_through_a_gate(address: &str) -> (Live, String) {
    const GATE: u16 = 2225;
    let live = Live::new();
    live.write(&[
        live.real_line(&format!("[127.0.0.1]:{GATE}"), GATE, "ssh-ed25519"),
        live.real_line(address, WITH_CERTIFICATE, "ssh-ed25519"),
    ]);
    let gate = live.server(GATE, None);
    let draft = crate::storage::tests::server(json!({
        "name": "behind the gate", "host": address, "username": "root", "port": 22,
        "password": "servmgrbox123", "jumpHostId": gate.id,
    }));
    let server = crate::storage::tests::save(&live.store, &draft);
    (live, server.id)
}

impl Live {
    /// Создаёт хранилище; файла ключей ещё нет.
    pub(crate) fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("servmgrbox-test-{}", uuid::Uuid::new_v4()));
        let known_hosts = dir.join("known_hosts");
        let store = Store::open(&dir.join("servmgrbox.db"), &dir.join("vault.bin"))
            .unwrap()
            .with_known_hosts(known_hosts.clone());
        store
            .unlock_credentials("master-password-for-tests")
            .unwrap();
        Self {
            store,
            dir,
            known_hosts,
        }
    }

    /// Сохраняет профиль root на этом порту.
    pub(crate) fn server(&self, port: u16, jump: Option<&str>) -> ServerProfile {
        let draft = crate::storage::tests::server(json!({
            "name": format!("port {port}"), "host": "127.0.0.1", "username": "root",
            "port": port, "password": "servmgrbox123", "jumpHostId": jump,
        }));
        crate::storage::tests::save(&self.store, &draft)
    }

    /// То же, но ключ сервера уже записан: подключение идёт без вопросов.
    pub(crate) fn trusted_server(&self, port: u16) -> ServerProfile {
        self.write(&[self.real_line(&format!("[127.0.0.1]:{port}"), port, "ssh-ed25519")]);
        self.server(port, None)
    }

    /// Профиль другого пользователя тестового сервера; ключ сервера уже
    /// записан.
    pub(crate) fn trusted_server_as(&self, port: u16, username: &str) -> ServerProfile {
        self.write(&[self.real_line(&format!("[127.0.0.1]:{port}"), port, "ssh-ed25519")]);
        let draft = crate::storage::tests::server(json!({
            "name": format!("{username} on port {port}"), "host": "127.0.0.1",
            "username": username, "port": port, "password": "servmgrbox123",
            "sudoPassword": "servmgrbox123",
        }));
        crate::storage::tests::save(&self.store, &draft)
    }

    /// Подключается со входом; возвращает текст ошибки.
    fn connect(&self, profile: &ServerProfile) -> Result<(), AppError> {
        SshClient::connect_with_cancellation(profile, &Cancellation::default(), &self.store)
            .map(|_| ())
    }

    /// Записывает файл ключей.
    pub(crate) fn write(&self, lines: &[String]) {
        std::fs::write(&self.known_hosts, lines.join("\n")).unwrap();
    }

    /// Строка с настоящим ключом сервера этого типа. Ключ читается один раз
    /// за прогон: соединения без входа OpenSSH тоже штрафует, и десяток
    /// тестов сразу запирал бы сервер для остальных.
    pub(crate) fn real_line(&self, names: &str, port: u16, algorithm: &str) -> String {
        type Keys = std::collections::HashMap<(u16, String), Vec<u8>>;
        static KEYS: std::sync::LazyLock<std::sync::Mutex<Keys>> =
            std::sync::LazyLock::new(Default::default);
        let mut keys = KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let key = keys
            .entry((port, algorithm.to_string()))
            .or_insert_with(|| Self::read_host_key(port, algorithm));
        line(names, key)
    }

    /// Ключ сервера этого типа; вход не выполняется.
    fn read_host_key(port: u16, algorithm: &str) -> Vec<u8> {
        let stream = TcpStream::connect(("127.0.0.1", port))
            .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up");
        let mut session = Session::new().unwrap();
        session.set_tcp_stream(stream);
        session.method_pref(MethodType::HostKey, algorithm).unwrap();
        session.handshake().unwrap();
        session.host_key().unwrap().0.to_vec()
    }
}

impl Drop for Live {
    /// Удаляет хранилище и файл ключей.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Вопрос о ключе сервера, встреченного впервые; тест падает на любой
/// другой ошибке.
fn unknown(error: AppError) -> UnknownHostKey {
    match error {
        AppError::HostKeyUnknown(key) => *key,
        other => panic!("{other}"),
    }
}

/// Вопрос об изменившемся ключе; тест падает на любой другой ошибке.
fn changed(error: AppError) -> ChangedHostKey {
    match error {
        AppError::HostKeyMismatch(key) => *key,
        other => panic!("{other}"),
    }
}

/// Любой записанный тип ключа подходит, а остальные случаи отвечают так же,
/// как `ssh`.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_host_keys_are_judged_like_openssh_does() {
    let live = Live::new();
    let server = live.server(PLAIN, None);
    let own = format!("[127.0.0.1]:{PLAIN}");
    for algorithm in ["ssh-ed25519", "ecdsa-sha2-nistp256", "rsa-sha2-512"] {
        live.write(&[live.real_line(&own, PLAIN, algorithm)]);
        assert_eq!(live.connect(&server), Ok(()), "{algorithm}");
    }
    let ed25519 = live.real_line(&own, PLAIN, "ssh-ed25519");
    let other = |names: &str| line(names, &key("ssh-ed25519", 1));

    live.write(&["garbage".to_string(), ed25519.clone()]);
    assert_eq!(live.connect(&server), Ok(()));
    live.write(&[live.real_line("127.0.0.?,[127.*]:*", PLAIN, "ssh-ed25519")]);
    assert_eq!(live.connect(&server), Ok(()));

    live.write(&[ed25519.clone(), format!("@revoked {ed25519}")]);
    let error = live.connect(&server).unwrap_err();
    assert!(error.to_string().contains("marked as revoked"), "{error}");
    live.write(&[other("127.0.0.1")]);
    unknown(live.connect(&server).unwrap_err());
    live.write(&[other(&own)]);
    changed(live.connect(&server).unwrap_err());
}

/// Полный круг: вопрос, согласие, вход, смена ключа, предупреждение,
/// замена, вход. Запись порта 22 остаётся.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_host_key_is_accepted_and_replaced() {
    let live = Live::new();
    let server = live.server(PLAIN, None);
    let question = unknown(live.connect(&server).unwrap_err());
    let shown = question.fingerprint.as_str();
    assert!(accept_host_key(&live.store, &server.id, "127.0.0.1", PLAIN, "SHA256:x").is_err());
    assert!(!live.known_hosts.exists());
    accept_host_key(&live.store, &server.id, "127.0.0.1", PLAIN, shown).unwrap();
    assert_eq!(live.connect(&server), Ok(()));

    let old = key("ecdsa-sha2-nistp256", 1);
    let neighbour = line("127.0.0.1", &old);
    live.write(&[
        neighbour.clone(),
        line(&format!("[127.0.0.1]:{PLAIN}"), &old),
    ]);
    let question = changed(live.connect(&server).unwrap_err());
    assert_eq!(
        question.old_fingerprints,
        [format!("ecdsa-sha2-nistp256 {}", fingerprint(&old))]
    );
    let shown = question.new_fingerprint.as_str();
    replace_host_key(&live.store, &server.id, "127.0.0.1", PLAIN, shown).unwrap();
    assert_eq!(live.connect(&server), Ok(()));
    let text = std::fs::read_to_string(&live.known_hosts).unwrap();
    assert!(text.starts_with(&format!("{neighbour}\n")), "{text}");
    assert_eq!(text.lines().count(), 2);
    // Обе записи находит и сам OpenSSH.
    for name in ["127.0.0.1".to_string(), format!("[127.0.0.1]:{PLAIN}")] {
        let found = std::process::Command::new("ssh-keygen")
            .args(["-F", &name, "-f"])
            .arg(&live.known_hosts)
            .output()
            .unwrap();
        assert!(found.status.success(), "{name}: {text}");
    }
}

/// Сертификат хоста не выдаётся за подмену, а о ключе промежуточного
/// сервера спрашивают так же, как о ключе цели.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_certificate_and_a_bastion_raise_no_false_alarm() {
    let _turn = firewall_server_turn();
    let live = Live::new();
    let gate = live.server(WITH_CERTIFICATE, None);
    let own = format!("[127.0.0.1]:{WITH_CERTIFICATE}");
    live.write(&[live.real_line(&own, WITH_CERTIFICATE, "ssh-ed25519")]);
    assert_eq!(live.connect(&gate), Ok(()));

    // Устаревшая запись другого типа выше верной тревоги не вызывает.
    live.write(&[
        line(&own, &key("ssh-rsa", 1)),
        live.real_line(&own, WITH_CERTIFICATE, "ssh-ed25519"),
    ]);
    assert_eq!(live.connect(&gate), Ok(()));

    // За промежуточным сервером стоит он же, на своём порту 22.
    std::fs::remove_file(&live.known_hosts).unwrap();
    let target = live.server(22, Some(&gate.id));
    for port in [WITH_CERTIFICATE, 22] {
        let question = unknown(live.connect(&target).unwrap_err());
        assert_eq!(question.port, port);
        let shown = question.fingerprint.as_str();
        accept_host_key(&live.store, &target.id, "127.0.0.1", port, shown).unwrap();
    }
    assert_eq!(live.connect(&target), Ok(()));

    // У цели тот же адрес, что у промежуточного сервера. Вопрос о нём
    // первый, и согласие относится к нему, а не к цели.
    std::fs::remove_file(&live.known_hosts).unwrap();
    let twin = live.server(WITH_CERTIFICATE, Some(&gate.id));
    let question = unknown(live.connect(&twin).unwrap_err());
    let shown = question.fingerprint.as_str();
    accept_host_key(&live.store, &twin.id, "127.0.0.1", WITH_CERTIFICATE, shown).unwrap();
    assert_eq!(live.connect(&gate), Ok(()));
}

/// Причина сбоя подключения к серверу из этого описания профиля.
fn failure_of(live: &Live, draft: serde_json::Value) -> ConnectionFailure {
    let profile = crate::storage::tests::save(&live.store, &crate::storage::tests::server(draft));
    let error = live.connect(&profile).unwrap_err();
    ConnectionFailure::of(&error)
        .cloned()
        .unwrap_or_else(|| panic!("no reason in: {error}"))
}

/// Настоящие сбои подключения получают свои шаги: закрытый порт, неверный
/// пароль, негодный и отсутствующий файл ключа, неизвестное имя.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_failed_connection_names_its_step() {
    let live = Live::new();
    live.write(&[
        live.real_line(&format!("[127.0.0.1]:{PLAIN}"), PLAIN, "ssh-ed25519"),
        live.real_line(
            &format!("[127.0.0.1]:{REJECTING}"),
            REJECTING,
            "ssh-ed25519",
        ),
    ]);

    // Порт только что был занят этим тестом и освобождён: его никто не слушает.
    let closed = TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let refused = failure_of(
        &live,
        json!({ "name": "closed", "host": "127.0.0.1", "username": "root", "port": closed, "password": "x" }),
    );
    assert_eq!(refused.step, ConnectionStep::Refused);
    assert_eq!(
        (refused.server.as_str(), refused.host.as_str(), refused.port),
        ("closed", "127.0.0.1", closed)
    );
    assert!(!refused.detail.is_empty() && refused.target.is_none());

    // Через `with_client`, как из команды: причина доходит целиком, а
    // отклонённый вход не пробуется второй раз.
    let wrong = crate::storage::tests::save(
        &live.store,
        &crate::storage::tests::server(json!({
            "name": "wrong password", "host": "127.0.0.1", "username": "root",
            "port": REJECTING, "password": "not-the-password",
        })),
    );
    let error = with_client(&ServerCall::new(&live.store, &wrong.id), |_, _| Ok(())).unwrap_err();
    let rejected = ConnectionFailure::of(&error).unwrap_or_else(|| panic!("{error}"));
    assert_eq!(rejected.step, ConnectionStep::Authentication);
    assert_eq!(rejected.server, "wrong password");
    assert!(!rejected.detail.is_empty());

    let garbage = live.dir.join("garbage-key");
    std::fs::write(&garbage, "this is not a private key\n").unwrap();
    let unreadable = failure_of(
        &live,
        json!({ "name": "bad key", "host": "127.0.0.1", "username": "root", "port": PLAIN, "authMethod": "privateKey", "keyPath": garbage }),
    );
    assert_eq!(
        unreadable.step,
        ConnectionStep::PrivateKey,
        "{unreadable:?}"
    );

    let missing = live.dir.join("no-such-key");
    let absent = failure_of(
        &live,
        json!({ "name": "no key", "host": "127.0.0.1", "username": "root", "port": PLAIN, "authMethod": "privateKey", "keyPath": missing }),
    );
    assert_eq!(absent.step, ConnectionStep::PrivateKey);
    assert!(
        absent.detail.starts_with(&missing.display().to_string()),
        "{}",
        absent.detail
    );

    // Имя в зоне `.invalid` не находится никогда (RFC 2606).
    let unknown = failure_of(
        &live,
        json!({ "name": "nowhere", "host": "servmgrbox-test.invalid", "username": "root", "port": 22, "password": "x" }),
    );
    assert_eq!(unknown.step, ConnectionStep::Resolve);
}

/// OpenSSH, который после отклонённых входов закрывает соединения сразу,
/// объяснён этими входами, а не только несостоявшимся рукопожатием. Свой
/// `sshd` со штрафом стоит за промежуточным сервером: остальных тестов штраф
/// не касается.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_pause_after_rejected_logins_is_explained() {
    const STRICT: u16 = 2299;
    let _turn = firewall_server_turn();
    let mut root = SshClient::connect_for_tests("127.0.0.1:2224", "root", "servmgrbox123").unwrap();
    root.exec_ok("/usr/sbin/sshd -p 2299 -o ListenAddress=127.0.0.1 -o PidFile=/run/sbx-strict.pid -o 'PerSourcePenalties=authfail:60s min:1s'")
        .unwrap();
    let live = Live::new();
    live.write(&[
        live.real_line(
            &format!("[127.0.0.1]:{WITH_CERTIFICATE}"),
            WITH_CERTIFICATE,
            "ssh-ed25519",
        ),
        live.real_line(
            &format!("[127.0.0.1]:{STRICT}"),
            WITH_CERTIFICATE,
            "ssh-ed25519",
        ),
    ]);
    let gate = live.server(WITH_CERTIFICATE, None);
    let good = live.server(STRICT, Some(&gate.id));
    let before = live.connect(&good);
    let wrong = json!({
        "name": "wrong", "host": "127.0.0.1", "username": "root", "port": STRICT,
        "password": "not-the-password", "jumpHostId": gate.id,
    });
    let first = failure_of(&live, wrong);
    let paused = live.connect(&good);
    root.exec_ok("kill $(cat /run/sbx-strict.pid)").unwrap();
    assert_eq!(before, Ok(()));
    assert_eq!(first.step, ConnectionStep::Authentication);
    let failure = ConnectionFailure::of(&paused.unwrap_err())
        .cloned()
        .unwrap();
    assert_eq!(failure.step, ConnectionStep::Penalized, "{failure:?}");
}

/// Способ, которого сервер не принимает, назван без попытки войти, а
/// отклонённый ключ сервер засчитывает один раз: вопрос о способах неудачей
/// не считается. Свои `sshd` стоят за промежуточным сервером; о неудачах
/// не с паролем они пишут только на уровне `VERBOSE`.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_rejected_login_says_what_the_server_accepts() {
    use LoginKind::{KeyboardInteractive, Password, PublicKey};
    const KEYS_ONLY: u16 = 2311;
    const PASSWORDS_ONLY: u16 = 2312;
    const BOTH: u16 = 2313;
    let _turn = firewall_server_turn();
    let mut root = SshClient::connect_for_tests("127.0.0.1:2224", "root", "servmgrbox123").unwrap();
    for (port, options) in [
        (
            KEYS_ONLY,
            "-o PasswordAuthentication=no -o KbdInteractiveAuthentication=no",
        ),
        (
            PASSWORDS_ONLY,
            "-o PubkeyAuthentication=no -o KbdInteractiveAuthentication=no",
        ),
        (BOTH, ""),
    ] {
        root.exec_ok(&format!(
            "rm -f /tmp/sbx-{port}.log; /usr/sbin/sshd -p {port} -E /tmp/sbx-{port}.log -o ListenAddress=127.0.0.1 -o PidFile=/run/sbx-{port}.pid -o PerSourcePenalties=no -o LogLevel=VERBOSE {options}"
        ))
        .unwrap();
    }
    let live = Live::new();
    live.write(
        &[WITH_CERTIFICATE, KEYS_ONLY, PASSWORDS_ONLY, BOTH].map(|port| {
            live.real_line(
                &format!("[127.0.0.1]:{port}"),
                WITH_CERTIFICATE,
                "ssh-ed25519",
            )
        }),
    );
    let key = live.dir.join("stranger");
    let made = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .status()
        .unwrap();
    assert!(made.success());
    let gate = live.server(WITH_CERTIFICATE, None);
    let attempt = |port: u16, with_key: bool| {
        let mut draft = json!({
            "name": format!("behind {port}"), "host": "127.0.0.1", "username": "root",
            "port": port, "password": "not-the-password", "jumpHostId": gate.id,
        });
        if with_key {
            draft["authMethod"] = json!("privateKey");
            draft["keyPath"] = json!(key);
        }
        let failure = failure_of(&live, draft);
        assert_eq!(failure.step, ConnectionStep::Authentication);
        *failure.login.unwrap()
    };
    let password_refused = attempt(KEYS_ONLY, false);
    let key_refused = attempt(PASSWORDS_ONLY, true);
    // Память об отказах различает серверы по тому, через кого к ним идут.
    let remembered = |port| {
        live.store.list_servers().unwrap().iter().any(|server| {
            server.port == port
                && server.jump_host_id.is_some()
                && was_rejected_recently(route_of(server))
        })
    };
    assert!(!remembered(KEYS_ONLY) && !remembered(PASSWORDS_ONLY));
    let key_rejected = attempt(BOTH, true);
    let password_rejected = attempt(BOTH, false);
    assert!(remembered(BOTH));
    let mut failures = |port: u16| {
        root.exec_ok(&format!(
            "sleep 0.3; kill $(cat /run/sbx-{port}.pid); grep -c '^Failed ' /tmp/sbx-{port}.log || true"
        ))
        .unwrap()
        .trim()
        .to_string()
    };
    let counted = [KEYS_ONLY, PASSWORDS_ONLY, BOTH].map(&mut failures);

    assert_eq!(password_refused.offers, Some(vec![PublicKey]));
    assert_eq!(password_refused.key, None);
    assert_eq!(key_refused.offers, Some(vec![Password]));
    assert_eq!(key_refused.key, Some(key.display().to_string()));
    assert_eq!(key_rejected.method, AuthMethod::PrivateKey);
    assert_eq!(key_rejected.username, "root");
    assert_eq!(
        key_rejected.offers,
        Some(vec![PublicKey, Password, KeyboardInteractive])
    );
    assert!(!password_rejected.second_factor);
    assert_eq!(counted[..2], ["0", "0"], "nothing was tried in vain");
    // По одной на ключ и на пароль. О входе вопросами, который идёт вслед за
    // паролем, этот `sshd` строки не пишет.
    assert_eq!(counted[2], "2");
}

/// Отказ во входе на промежуточный сервер называет его, а не конечный.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_failure_on_a_bastion_names_the_bastion() {
    let live = Live::new();
    live.write(&[live.real_line(
        &format!("[127.0.0.1]:{REJECTING}"),
        REJECTING,
        "ssh-ed25519",
    )]);
    let gate = crate::storage::tests::save(
        &live.store,
        &crate::storage::tests::server(json!({
            "name": "gate", "host": "127.0.0.1", "username": "root", "port": REJECTING,
            "password": "not-the-password",
        })),
    );
    let failure = failure_of(
        &live,
        json!({ "name": "behind", "host": "127.0.0.1", "username": "root", "port": 22, "password": "servmgrbox123", "jumpHostId": gate.id }),
    );
    assert_eq!(failure.step, ConnectionStep::Authentication);
    assert_eq!(
        (
            failure.server.as_str(),
            failure.port,
            failure.target.as_deref()
        ),
        ("gate", REJECTING, Some("behind"))
    );
}
