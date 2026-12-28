//! Переход на ключ на настоящих серверах; запуск описан в
//! `remote_write::live_tests`. Ключи — временные, `~/.ssh` пользователя тесты не
//! открывают.
//!
//! Входы, которые сервер должен отклонить, идут на Debian: его OpenSSH ещё не
//! закрывает адрес за неудачи, а Alpine закрывает.

use super::keys::{create, prepare};
use super::*;
use crate::credentials::{Secret, SecretKind};
use crate::key_login_failure::LeftKey;
use crate::private_keys::tests::Folder;
use crate::ssh::live_tests::{systemd_server, Live};
use crate::ssh::{cancel_operation, disconnect_server, Cancellation};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::MutexGuard;
use std::thread;

/// Alpine с новым OpenSSH.
const ALPINE: u16 = 2222;
/// Debian с systemd: на нём меняют настройки sshd.
const DEBIAN: u16 = 2225;
const PASSWORD: &str = "servmgrbox123";
const PHRASE: &str = "right words, фраза";
/// Файл, которым тесты дополняют настройки sshd на Debian.
const SSHD_PART: &str = "/etc/ssh/sshd_config.d/zz-key-login.conf";

/// Новый пользователь на сервере, его профиль с паролем и папка ключей.
struct Bench {
    live: Live,
    server: ServerProfile,
    root: SshClient,
    folder: Folder,
    port: u16,
    user: &'static str,
    _turn: MutexGuard<'static, ()>,
}

impl Bench {
    /// Заводит пользователя заново: ключей у него ещё нет.
    fn new(port: u16, user: &'static str) -> Self {
        let turn = if port == DEBIAN {
            systemd_server().2
        } else {
            crate::authorized_keys::live_tests::turn()
        };
        let root = client(port, "root");
        let live = Live::new();
        let server = live.trusted_server_as(port, user);
        let mut bench = Self {
            live,
            server,
            root,
            folder: Folder::new(),
            port,
            user,
            _turn: turn,
        };
        bench.recreate(user);
        bench
    }

    /// Создаёт пользователя с общим паролем; прежний удаляется вместе с папкой.
    fn recreate(&mut self, user: &str) {
        self.root
            .exec_ok(&format!(
                "rm -f {SSHD_PART}; {{ userdel -rf {user} || deluser --remove-home {user}; }} >/dev/null 2>&1; rm -rf /home/{user}; if command -v useradd >/dev/null; then useradd -m -s /bin/sh {user}; else adduser -D {user}; fi && echo '{user}:{PASSWORD}' | chpasswd 2>&1"
            ))
            .unwrap();
    }

    /// Обращение к серверу этого профиля.
    fn call(&self) -> ServerCall {
        ServerCall::new(&self.live.store, &self.server.id)
    }

    /// Создаёт ключ и возвращает его путь.
    fn key(&self, phrase: Option<&str>) -> String {
        let phrase = phrase.map(|text| Secret::from(text.to_string()));
        create(&self.folder.0, phrase.as_ref()).unwrap().path
    }

    /// Строка ключа для файла на сервере.
    fn line(path: &str) -> String {
        std::fs::read_to_string(format!("{path}.pub")).unwrap()
    }

    /// Файл ключей на сервере; пусто, если его нет.
    fn keys_on_server(&mut self) -> String {
        let user = self.user;
        self.root
            .exec_ok(&format!(
                "cat /home/{user}/.ssh/authorized_keys 2>/dev/null; true"
            ))
            .unwrap()
    }

    /// Кладёт пользователю файл ключей с этим содержимым.
    fn put_keys(&mut self, content: &str) {
        let user = self.user;
        let file = format!("/home/{user}/.ssh/authorized_keys");
        self.root
            .exec_with_input(
                &format!("mkdir -p -m 700 /home/{user}/.ssh && cat >{file} && chmod 600 {file} && chown -R {user} /home/{user}/.ssh"),
                Some(content.as_bytes()),
            )
            .unwrap()
            .successful()
            .unwrap();
    }

    /// Переводит сервер на ключ и проверяет, что ни закрытая половина, ни фраза в
    /// ответ не попали.
    fn switch(
        &self,
        path: &str,
        phrase: Option<&str>,
        settings: Option<&SshdSettings>,
    ) -> Result<ServerSaveResult, AppError> {
        let choice = LoginKeyChoice::File {
            path: path.to_string(),
            phrase: phrase.map(|text| Secret::from(text.to_string())),
        };
        let outcome = switch(&self.call(), &choice, settings);
        let told = match &outcome {
            Ok(saved) => format!("{} {saved:?}", serde_json::to_string(saved).unwrap()),
            Err(error) => format!(
                "{} {error:?} {error}",
                serde_json::to_string(error).unwrap()
            ),
        };
        let private = std::fs::read_to_string(path).unwrap();
        assert!(!told.contains(PHRASE), "{told}");
        for part in private.lines().filter(|line| !line.starts_with("-----")) {
            assert!(!told.contains(part), "{told}");
        }
        outcome
    }

    /// Переход, который должен сорваться: вход остаётся по паролю и работает.
    fn refused(
        &self,
        path: &str,
        phrase: Option<&str>,
        settings: Option<&SshdSettings>,
    ) -> KeyLoginFailure {
        let error = self.switch(path, phrase, settings).unwrap_err();
        let failure = KeyLoginFailure::of(&error).unwrap_or_else(|| panic!("{error}"));
        self.still_by_password();
        failure.clone()
    }

    /// Настройки прежние, и по паролю сервер пускает.
    fn still_by_password(&self) {
        let now = self.live.store.get_server(&self.server.id).unwrap();
        assert_eq!(now.auth_method, AuthMethod::Password);
        assert_eq!(profile_key(&now), profile_key(&self.server));
        client(self.port, self.user).disconnect();
    }

    /// Сколько соединений этого пользователя сервер закрыл, не впустив.
    fn refusals(&mut self) -> usize {
        let user = self.user;
        let count = self.root.exec_ok(&format!(
            "sleep 0.5; journalctl -u ssh -o cat | grep -c 'authenticating user {user} ' || true"
        ));
        count.unwrap().trim().parse().unwrap()
    }

    /// Дополняет настройки sshd на Debian и ждёт, пока он их прочтёт.
    fn sshd(&mut self, part: &str) {
        self.root
            .exec_ok(&format!(
                "printf '{part}' >{SSHD_PART} && sshd -t && systemctl reload ssh && sleep 0.3"
            ))
            .unwrap();
    }
}

impl Drop for Bench {
    /// Возвращает серверу его настройки и закрывает соединения.
    fn drop(&mut self) {
        disconnect_server(&self.server.id);
        let reload = "systemctl reload ssh 2>/dev/null; true";
        let _ = self.root.exec(&format!("rm -f {SSHD_PART}; {reload}"));
    }
}

/// Соединение по паролю мимо приложения.
fn client(port: u16, user: &str) -> SshClient {
    SshClient::connect_for_tests(&format!("127.0.0.1:{port}"), user, PASSWORD)
        .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up")
}

/// Настройки sshd, с которыми вход по ключу работает.
fn usual() -> SshdSettings {
    SshdSettings {
        key_files: vec![".ssh/authorized_keys".to_string()],
        key_command: false,
        pubkey: true,
        key_alone: true,
        password: Some(true),
        strict_modes: true,
        required_rsa_size: 2048,
        algorithms: vec!["ssh-ed25519".to_string()],
    }
}

/// Сервер переходит на ключ с фразой, пароли остаются, а второй сервер переходит
/// на тот же ключ без ввода фразы.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_server_moves_to_a_key_and_the_next_one_follows() {
    for (port, user, next) in [
        (ALPINE, "keylogin1", "keylogin2"),
        (DEBIAN, "keylogin3", "keylogin4"),
    ] {
        let mut bench = Bench::new(port, user);
        let path = bench.key(Some(PHRASE));
        let saved = bench.switch(&path, Some(PHRASE), Some(&usual())).unwrap();
        assert_eq!(saved.invalidated_server_ids, [bench.server.id.as_str()]);
        assert_eq!(saved.server.auth_method, AuthMethod::PrivateKey);
        assert_eq!(saved.server.key_path.as_ref(), Some(&path));
        assert_eq!(bench.keys_on_server(), Bench::line(&path));

        // Дальше приложение входит уже ключом.
        disconnect_server(&bench.server.id);
        let who = with_client(&bench.call(), |client, profile| {
            assert_eq!(profile.auth_method, AuthMethod::PrivateKey);
            client.exec_ok("id -un")
        });
        assert_eq!(who.unwrap().trim(), user);
        let secret = |kind| bench.live.store.get_secret(&bench.server.id, kind).unwrap();
        for (kind, text) in [
            (SecretKind::Password, PASSWORD),
            (SecretKind::SudoPassword, PASSWORD),
            (SecretKind::KeyPassphrase, PHRASE),
        ] {
            assert_eq!(
                secret(kind).map(|text| text.to_string()).as_deref(),
                Some(text)
            );
        }
        // Пароль на сервере не тронут.
        client(port, user).disconnect();

        // Второй раз переходить не с чего.
        let error = bench.switch(&path, None, None).unwrap_err();
        assert_eq!(
            KeyLoginFailure::of(&error).unwrap().reason,
            KeyLoginReason::SettingsChanged
        );

        bench.recreate(next);
        let second = bench.live.trusted_server_as(port, next);
        let choice = LoginKeyChoice::File { path, phrase: None };
        let call = ServerCall::new(&bench.live.store, &second.id);
        switch(&call, &choice, None).unwrap();
        disconnect_server(&second.id);
        with_client(&call, |client, _| client.exec_ok("true")).unwrap();
        disconnect_server(&second.id);
    }
}

/// Известная помеха называется до записи: файла ключей не появляется, а прежний
/// остаётся байт в байт. Команда ключа с `command=` не запускается.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_known_hindrance_stops_before_writing() {
    let mut bench = Bench::new(ALPINE, "keylogin5");
    let path = bench.key(None);
    let off = SshdSettings {
        pubkey: false,
        ..usual()
    };
    let failure = bench.refused(&path, None, Some(&off));
    assert_eq!(failure.reason, KeyLoginReason::Obstacle);
    assert_eq!(failure.obstacle, Some(KeyObstacle::PubkeyOff));
    let both = SshdSettings {
        key_alone: false,
        ..usual()
    };
    let failure = bench.refused(&path, None, Some(&both));
    assert_eq!(failure.reason, KeyLoginReason::NeedsMore);
    let other = SshdSettings {
        algorithms: vec!["rsa-sha2-512".to_string()],
        ..usual()
    };
    let failure = bench.refused(&path, None, Some(&other));
    assert_eq!(failure.reason, KeyLoginReason::Unfit);
    bench.root.exec_ok("chmod 777 /home/keylogin5").unwrap();
    let failure = bench.refused(&path, None, Some(&usual()));
    assert!(
        matches!(failure.obstacle, Some(KeyObstacle::Writable { path }) if path == "/home/keylogin5")
    );
    bench.root.exec_ok("chmod 755 /home/keylogin5").unwrap();
    assert_eq!(bench.keys_on_server(), "");

    let forced = format!(
        "# mine\ncommand=\"touch /tmp/keylogin5-ran\" {}",
        Bench::line(&path)
    );
    bench.root.exec_ok("rm -f /tmp/keylogin5-ran").unwrap();
    bench.put_keys(&forced);
    let failure = bench.refused(&path, None, None);
    assert_eq!(failure.reason, KeyLoginReason::Restricted);
    assert_eq!(bench.keys_on_server(), forced);
    bench.root.exec_ok("test ! -e /tmp/keylogin5-ran").unwrap();

    // Отменённый до записи переход ничего не меняет.
    let call = bench.call().within("key-login-cancelled");
    bench.put_keys("");
    cancel_operation("key-login-cancelled");
    let choice = LoginKeyChoice::File { path, phrase: None };
    let error = switch(&call, &choice, None).unwrap_err();
    assert!(error.is_cancelled(), "{error}");
    assert_eq!(bench.keys_on_server(), "");
    bench.still_by_password();
}

/// Сервер отклонил ключ: попытка одна, своя строка убрана, чужая на месте, а
/// вероятная помеха названа.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_rejected_key_is_taken_back() {
    let mut bench = Bench::new(DEBIAN, "keylogin6");
    let path = bench.key(None);
    let other = Bench::line(&bench.key(None));
    bench.put_keys(&other);
    bench.root.exec_ok("chmod 777 /home/keylogin6").unwrap();
    // В журнале остались и прошлые прогоны.
    let before = bench.refusals();
    let failure = bench.refused(&path, None, None);
    assert_eq!(failure.reason, KeyLoginReason::LoginFailed);
    let connection = failure.connection.unwrap();
    assert_eq!(connection.step, ConnectionStep::Authentication);
    assert!(connection.counted);
    assert!(
        matches!(failure.obstacle, Some(KeyObstacle::Writable { path }) if path == "/home/keylogin6")
    );
    assert_eq!(failure.left, None);
    assert_eq!(bench.keys_on_server(), other);
    assert_eq!(bench.refusals(), before + 1, "the key was not tried once");

    // Ключ, который был здесь раньше, остаётся и после неудачи.
    let own = format!("{other}{}", Bench::line(&path));
    bench.put_keys(&own);
    let failure = bench.refused(&path, None, None);
    assert_eq!(failure.reason, KeyLoginReason::LoginFailed);
    assert_eq!(bench.keys_on_server(), own);
}

/// Настройки сервера неизвестны, а вход по ключу запрещён или мало одного ключа:
/// решает проверочный вход. Впустивший, но не выполнивший команду, тоже отказ.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_unknown_settings_are_settled_by_the_login() {
    let mut bench = Bench::new(DEBIAN, "keylogin7");
    let path = bench.key(None);
    bench.sshd("Match User keylogin7\\n  PubkeyAuthentication no\\n");
    let failure = bench.refused(&path, None, None);
    assert_eq!(failure.reason, KeyLoginReason::LoginFailed);
    // Способ, которого сервер не принимает, не пробуют: неудачи он не засчитал.
    assert!(failure
        .connection
        .is_some_and(|connection| !connection.counted));
    assert_eq!(bench.keys_on_server(), "");

    bench.sshd("Match User keylogin7\\n  AuthenticationMethods publickey,password password\\n");
    let failure = bench.refused(&path, None, None);
    assert_eq!(failure.reason, KeyLoginReason::LoginFailed);
    assert_eq!(bench.keys_on_server(), "");

    bench.sshd("");
    // Открытое соединение помнит прежнюю оболочку, а новое получает уже эту.
    with_client(&bench.call(), |client, _| client.exec_ok("true")).unwrap();
    bench
        .root
        .exec_ok("usermod -s /usr/sbin/nologin keylogin7")
        .unwrap();
    let failure = bench.refused(&path, None, None);
    assert_eq!(failure.reason, KeyLoginReason::NoShell);
    assert_eq!((failure.left, bench.keys_on_server().as_str()), (None, ""));
}

/// Вход проверен, а записать настройки не вышло: строка убрана, вход прежний.

#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_failed_save_undoes_everything() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut bench = Bench::new(ALPINE, "keylogin8");
    let path = bench.key(Some(PHRASE));
    let folder = bench
        .live
        .store
        .known_hosts_path()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    let allow = |mode| {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    with_client(&bench.call(), |client, _| client.exec_ok("true")).unwrap();
    allow(0o500);
    let error = bench.switch(&path, Some(PHRASE), None);
    allow(0o700);
    let error = error.unwrap_err();
    let failure = KeyLoginFailure::of(&error).unwrap_or_else(|| panic!("{error}"));
    assert_eq!(failure.reason, KeyLoginReason::NotSaved);
    assert_eq!(
        (failure.left.as_ref(), bench.keys_on_server().as_str()),
        (None, "")
    );
    bench.still_by_password();
    let phrase = bench
        .live
        .store
        .get_secret(&bench.server.id, SecretKind::KeyPassphrase);
    assert!(phrase.unwrap().is_none());
}

/// Посредник между приложением и сервером: первое соединение работает, а второе
/// обрывает оба, и новых он не принимает.
fn wire_cut_by_the_second_connection(port: u16) -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let own = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (near, _) = listener.accept().unwrap();
        let far = TcpStream::connect(("127.0.0.1", port)).unwrap();
        for (from, to) in [(&near, &far), (&far, &near)] {
            let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
            thread::spawn(move || std::io::copy(&mut from, &mut to));
        }
        let second = listener.accept();
        drop(listener);
        for socket in [&near, &far] {
            let _ = socket.shutdown(Shutdown::Both);
        }
        drop(second);
    });
    own
}

/// Связь пропала между записью и проверкой: вход прежний, и сказано, что строка
/// могла остаться.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_lost_connection_names_what_may_be_left() {
    let mut bench = Bench::new(ALPINE, "keylogin9");
    let path = bench.key(None);
    let port = wire_cut_by_the_second_connection(ALPINE);
    let line = |name: String| bench.live.real_line(&name, ALPINE, "ssh-ed25519");
    bench.live.write(&[line(format!("[127.0.0.1]:{port}"))]);
    let draft = crate::storage::tests::server(serde_json::json!({
        "name": "cut", "host": "127.0.0.1", "username": "keylogin9", "port": port,
        "password": PASSWORD,
    }));
    let cut = crate::storage::tests::save(&bench.live.store, &draft);
    let choice = LoginKeyChoice::File {
        path: path.clone(),
        phrase: None,
    };
    let call = ServerCall::new(&bench.live.store, &cut.id);
    let error = switch(&call, &choice, None).unwrap_err();
    disconnect_server(&cut.id);
    let failure = KeyLoginFailure::of(&error).unwrap_or_else(|| panic!("{error}"));
    assert_eq!(failure.reason, KeyLoginReason::LoginFailed);
    assert_eq!(
        failure.left,
        Some(LeftKey {
            path: "/home/keylogin9/.ssh/authorized_keys".to_string(),
            sure: false
        })
    );
    assert_eq!(bench.keys_on_server(), Bench::line(&path));
    let now = bench.live.store.get_server(&cut.id).unwrap();
    assert_eq!(now.auth_method, AuthMethod::Password);
}

/// Ключ агента и сервер за промежуточным: промежуточный входит своим паролем, а
/// сервер — новым ключом.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_key_of_an_agent_works_behind_a_bastion() {
    use crate::agent_login::live_tests::SoftAgent;
    let mut bench = Bench::new(DEBIAN, "keylogin10");
    bench.live.write(&[
        bench
            .live
            .real_line(&format!("[127.0.0.1]:{DEBIAN}"), DEBIAN, "ssh-ed25519"),
        bench.live.real_line("127.0.0.1", DEBIAN, "ssh-ed25519"),
    ]);
    let gate = bench.live.server(DEBIAN, None);
    let draft = crate::storage::tests::server(serde_json::json!({
        "name": "behind", "host": "127.0.0.1", "username": "keylogin10", "port": 22,
        "password": PASSWORD, "jumpHostId": gate.id,
    }));
    let target = crate::storage::tests::save(&bench.live.store, &draft);
    let call = ServerCall::new(&bench.live.store, &target.id);
    let agent = SoftAgent::new("ssh-ed25519");
    let choice = LoginKeyChoice::Agent {
        public_key: agent.line().to_string(),
    };
    let mut login = prepare(&bench.live.store, &target, &choice).unwrap();
    login.profile.agent_path = Some(agent.path());
    let saved = move_to(&call, &login, None).unwrap();
    assert_eq!(saved.server.auth_method, AuthMethod::Agent);
    assert_eq!(bench.keys_on_server(), format!("{}\n", agent.line()));
    disconnect_server(&target.id);
    let fresh = SshClient::connect_with_cancellation(
        &saved.server,
        &Cancellation::default(),
        &bench.live.store,
    );
    fresh.unwrap().disconnect();

    // Ключ с фразой за тем же промежуточным: фраза относится только к серверу.
    let path = bench.key(Some(PHRASE));
    let draft = crate::storage::tests::server(serde_json::json!({
        "name": "behind too", "host": "127.0.0.1", "username": "keylogin10", "port": 22,
        "password": PASSWORD, "jumpHostId": gate.id,
    }));
    let target = crate::storage::tests::save(&bench.live.store, &draft);
    let call = ServerCall::new(&bench.live.store, &target.id);
    let phrase = Some(Secret::from(PHRASE.to_string()));
    let choice = LoginKeyChoice::File { path, phrase };
    let saved = switch(&call, &choice, None).unwrap();
    assert_eq!(saved.server.auth_method, AuthMethod::PrivateKey);
    disconnect_server(&target.id);
}
