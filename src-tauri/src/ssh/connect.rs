//! Путь к серверу: промежуточные серверы один за другим, рукопожатие и вход на
//! каждом.

use super::bastion::{self, WayGuard};
use super::exec::COMMAND_TIMEOUT;
use super::failure::{connect_step, handshake_failure_step, ConnectionFailure, ConnectionStep};
use super::host_key::{prefer_known_key_types, verify_host_key};
use super::login::{self, ready_agent};
use super::operations::Cancellation;
use super::visit::VisitWatch;
use super::{set_patience, SshClient, KEEPALIVE_INTERVAL_SECONDS};
use crate::app_error::Refusal as _;
use crate::credentials::{Secret, SecretKind};
use crate::dial::{dial, was_rejected_recently, DialFailure, Entry, Route};
use crate::models::{AuthMethod, ServerProfile};
use crate::storage::Store;
use crate::AppError;
use ssh2::Session;
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;
use zeroize::Zeroizing;

/// Сколько серверов может быть в пути вместе с конечным.
const CHAIN_LIMIT: usize = 16;
/// Сколько раз проверять вход, если пропадает сеть.
const LOGIN_CHECKS: u32 = 2;
/// Пауза между такими проверками.
const LOGIN_CHECK_PAUSE: Duration = Duration::from_secs(1);

/// Обстоятельства подключения, общие для всех серверов пути.
pub(super) struct Attempt<'a> {
    pub store: &'a Store,
    pub cancellation: &'a Cancellation,
    /// Первое это подключение или проверка доступа.
    pub entry: Entry,
    /// Сторож визита, если это визит.
    pub watch: Option<&'a VisitWatch>,
    /// Фраза ключа, которой в хранилище ещё нет, и сервер, к которому она относится.
    trial: Option<(&'a str, &'a Secret)>,
    /// Слежение за путём через промежуточные серверы.
    way: WayGuard,
}

/// Сеанс после рукопожатия. Входа ещё нет, и ключ сервера не проверен.
pub(super) struct Greeted {
    pub session: Session,
    /// Сокет сеанса.
    pub socket: TcpStream,
    /// Адрес, с которым соединён этот компьютер.
    pub address: SocketAddr,
}

impl<'a> Attempt<'a> {
    /// Подключение, которое прекращает эта отмена.
    pub(super) fn new(
        store: &'a Store,
        cancellation: &'a Cancellation,
        entry: Entry,
        watch: Option<&'a VisitWatch>,
    ) -> Self {
        Self {
            store,
            cancellation,
            entry,
            watch,
            trial: None,
            way: WayGuard::new(cancellation),
        }
    }

    /// Секрет для входа на этот сервер: из проверяемых настроек или из хранилища.
    pub(super) fn secret(
        &self,
        profile: &ServerProfile,
        kind: SecretKind,
    ) -> Result<Option<Zeroizing<String>>, AppError> {
        match self.trial {
            Some((server_id, phrase))
                if server_id == profile.id && matches!(kind, SecretKind::KeyPassphrase) =>
            {
                Ok(Some(Zeroizing::new(phrase.to_string())))
            }
            _ => self.store.get_secret(&profile.id, kind),
        }
    }

    /// Подключается к серверу через все его промежуточные и входит на каждый.
    pub(super) fn connect(&self, profile: &ServerProfile) -> Result<SshClient, AppError> {
        let entered = self.enter(profile, &bastions_of(profile, self.store)?);
        // Визит держится за свою отмену до конца: с ней он и заканчивается.
        if self.watch.is_none() {
            if entered.is_err() && self.is_cut(profile) {
                return Err(AppError::CANCELLED);
            }
            self.way.release();
        }
        entered
    }

    /// Закрыто ли соединение с этим сервером отсюда. libssh2 путает это с отказом
    /// самого сервера: сторож визита закрывает сокет, а отмена — путь через
    /// промежуточный сервер.
    pub(super) fn is_cut(&self, profile: &ServerProfile) -> bool {
        match self.watch {
            Some(watch) => watch.ended().is_some(),
            None => profile.jump_host_id.is_some() && self.cancellation.is_requested(),
        }
    }

    /// Подключается к серверу через эти промежуточные, от ближайшего к нему, и
    /// входит на него.
    fn enter(
        &self,
        profile: &ServerProfile,
        bastions: &[ServerProfile],
    ) -> Result<SshClient, AppError> {
        // Без ключа у агента незачем беспокоить сервер: брошенный вход он
        // посчитал бы неудачным.
        let agent = match profile.auth_method {
            AuthMethod::Agent => Some(ready_agent(profile, self.cancellation)?),
            AuthMethod::Password | AuthMethod::PrivateKey => None,
        };
        let greeted = self.greet(profile, bastions)?;
        verify_host_key(&greeted.session, profile, self.store)?;
        login::login(&greeted.session, profile, self, agent.as_ref())?;
        greeted
            .session
            .set_keepalive(true, KEEPALIVE_INTERVAL_SECONDS);
        self.cancellation.check()?;
        Ok(SshClient::new(greeted))
    }

    /// Открывает соединение и согласует ключи. На сам сервер не входит, а
    /// промежуточные проходит как обычно: с проверкой ключа и входом.
    pub(super) fn greet(
        &self,
        profile: &ServerProfile,
        bastions: &[ServerProfile],
    ) -> Result<Greeted, AppError> {
        self.cancellation.check()?;
        let (tcp, address) = match bastions.split_first() {
            Some((nearest, further)) => {
                let bastion = self
                    .enter(nearest, further)
                    .map_err(|error| bastion::explained(&nearest.name, &profile.name, error))?;
                let address = bastion.address;
                let way = bastion::stream(bastion, profile, self.way.clone())?;
                (way, address)
            }
            None => self.reach(profile)?,
        };
        self.cancellation.check()?;
        let failed = |error: &dyn std::fmt::Display| -> AppError {
            format!("Could not create SSH session: {error}").into()
        };
        let socket = tcp.try_clone().map_err(|error| failed(&error))?;
        let mut session = Session::new().map_err(|error| failed(&error))?;
        session.set_tcp_stream(tcp);
        set_patience(&session, COMMAND_TIMEOUT);
        prefer_known_key_types(&session, profile, self.store)?;
        session.handshake().map_err(|error| {
            let rejected_recently = was_rejected_recently(route_of(profile));
            let step = handshake_failure_step(error.code(), rejected_recently);
            AppError::from(ConnectionFailure::new(step, profile, error.message()))
        })?;
        self.cancellation.check()?;
        Ok(Greeted {
            session,
            socket,
            address,
        })
    }

    /// Соединяется с самим сервером, без промежуточных.
    fn reach(&self, profile: &ServerProfile) -> Result<(TcpStream, SocketAddr), AppError> {
        let may_continue = || self.cancellation.check();
        let reached = dial(&profile.host, profile.port, self.entry, may_continue);
        let (tcp, address) = reached.map_err(|failure| match failure {
            DialFailure::Stopped(error) => error,
            DialFailure::Unresolved(detail) => {
                ConnectionFailure::new(ConnectionStep::Resolve, profile, detail).into()
            }
            DialFailure::Unreachable(kind, detail) => match connect_step(kind) {
                Some(step) => ConnectionFailure::new(step, profile, detail).into(),
                None => format!("Could not reach {}: {detail}", profile.host).into(),
            },
        })?;
        if let Some(watch) = self.watch {
            watch.hold(&tcp)?;
        }
        Ok((tcp, address))
    }
}

/// Промежуточные серверы на пути к этому: от ближайшего к нему до того, с которым
/// соединяется этот компьютер.
pub(super) fn bastions_of(
    profile: &ServerProfile,
    store: &Store,
) -> Result<Vec<ServerProfile>, AppError> {
    let mut bastions: Vec<ServerProfile> = Vec::new();
    loop {
        let last = bastions.last().unwrap_or(profile);
        let Some(id) = last.jump_host_id.as_deref() else {
            return Ok(bastions);
        };
        if id == profile.id || bastions.iter().any(|passed| passed.id == id) {
            return Err("Bastion profiles contain a connection cycle".into());
        }
        if bastions.len() + 1 >= CHAIN_LIMIT {
            return Err(format!("Bastion chains are limited to {CHAIN_LIMIT} profiles").into());
        }
        let next = store
            .get_server(id)
            .map_err(|_| format!("The bastion selected for {} no longer exists", last.name))?;
        bastions.push(next);
    }
}

/// Каким путём приходят на сервер этого профиля.
pub(super) fn route_of(profile: &ServerProfile) -> Route {
    Route {
        jump: profile.jump_host_id.clone(),
        host: profile.host.clone(),
        port: profile.port,
    }
}

impl SshClient {
    /// Подключается к серверу и входит на него.
    pub(crate) fn connect_with_cancellation(
        profile: &ServerProfile,
        cancellation: &Cancellation,
        store: &Store,
    ) -> Result<Self, AppError> {
        Attempt::new(store, cancellation, Entry::Fresh, None).connect(profile)
    }

    /// То же, когда ответить на вопрос некому. Не начинает подключения, если для
    /// него нужны мастер-пароль или подпись агента, хотя бы на промежуточном
    /// сервере: агент мог бы показать своё окно, а на вопрос никто не ответит.
    pub(super) fn connect_unattended(
        profile: &ServerProfile,
        cancellation: &Cancellation,
        store: &Store,
    ) -> Result<Self, AppError> {
        let uses_agent = |server: &ServerProfile| server.auth_method == AuthMethod::Agent;
        if uses_agent(profile) || bastions_of(profile, store)?.iter().any(uses_agent) {
            return Err(AppError::NEEDS_PERSON);
        }
        ensure_login_secrets(profile, store)?;
        Self::connect_with_cancellation(profile, cancellation, store)
    }

    /// Подключается ещё раз туда же, куда ведёт это соединение: проверка, что
    /// сервер по-прежнему пускает. При подключении через промежуточный сервер
    /// это относится к участку до него.
    pub(crate) fn connect_again(
        &self,
        profile: &ServerProfile,
        store: &Store,
    ) -> Result<Self, AppError> {
        self.enter_again(profile, None, store)
    }

    /// То же с фразой ключа, которой в хранилище ещё нет.
    fn enter_again(
        &self,
        profile: &ServerProfile,
        phrase: Option<&Secret>,
        store: &Store,
    ) -> Result<Self, AppError> {
        let entry = Entry::Again(self.address);
        let cancellation = Cancellation::default();
        let attempt = Attempt {
            trial: phrase.map(|phrase| (profile.id.as_str(), phrase)),
            ..Attempt::new(store, &cancellation, entry, None)
        };
        attempt.connect(profile)
    }

    /// Проверяет вход с этими настройками, сохранены они или ещё нет: `phrase` —
    /// фраза ключа, которой нет в хранилище. Сеть могла моргнуть, поэтому попыток
    /// несколько, но отказ во входе не повторяется: OpenSSH штрафует за него адрес.
    pub(crate) fn check_login(
        &self,
        profile: &ServerProfile,
        phrase: Option<&Secret>,
        store: &Store,
    ) -> Result<Self, AppError> {
        let mut attempt = 1;
        loop {
            let error = match self.enter_again(profile, phrase, store) {
                Ok(fresh) => return Ok(fresh),
                Err(error) => error,
            };
            let refused = error.is_question()
                || ConnectionFailure::of(&error).is_some_and(|failure| failure.step.needs_user());
            if refused || attempt == LOGIN_CHECKS {
                return Err(error);
            }
            attempt += 1;
            std::thread::sleep(LOGIN_CHECK_PAUSE);
        }
    }
}

/// Есть ли чем войти на этот сервер заново: доступны ли секреты его и
/// промежуточных серверов, а при входе через агент — есть ли у агента ключ.
/// Ошибка — просьба отпереть хранилище или причина с агентом. Подписи у агента
/// не просит: лишний запрос подтверждения ничего бы не обещал.
///
/// Спрашивают об этом до изменения, которое проверяется новым входом. Соединение
/// могло открыться раньше, чем хранилище заперли, и тогда проверка не удалась бы
/// уже после изменения.
pub(crate) fn ensure_login_secrets(profile: &ServerProfile, store: &Store) -> Result<(), AppError> {
    let bastions = bastions_of(profile, store)?;
    for server in std::iter::once(profile).chain(&bastions) {
        let secret = match server.auth_method {
            AuthMethod::Password => SecretKind::Password,
            AuthMethod::PrivateKey => SecretKind::KeyPassphrase,
            AuthMethod::Agent => {
                ready_agent(server, &Cancellation::default())?;
                continue;
            }
        };
        store.get_secret(&server.id, secret)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::app_error::Refusal;
    #[cfg(unix)]
    use crate::ssh_agent;
    use crate::storage::tests::{save, server, TempStore};
    use serde_json::json;
    #[cfg(unix)]
    use std::net::TcpListener;

    /// Сохраняет серверы цепочкой: каждый следующий идёт через предыдущий.
    fn chain(store: &Store, length: usize) -> Vec<ServerProfile> {
        let mut saved: Vec<ServerProfile> = Vec::new();
        for index in 0..length {
            let jump = saved.last().map(|server| server.id.clone());
            saved.push(save(
                store,
                &server(json!({ "name": format!("s{index}"), "jumpHostId": jump })),
            ));
        }
        saved
    }

    /// Путь идёт от ближайшего к цели промежуточного сервера к первому, а
    /// слишком длинный не начинается вовсе.
    #[test]
    fn the_way_starts_next_to_the_target() {
        let temp = TempStore::new();
        let servers = chain(&temp.store, CHAIN_LIMIT + 1);
        let names = |target: &ServerProfile| {
            bastions_of(target, &temp.store).map(|way| {
                way.into_iter()
                    .map(|server| server.name)
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(names(&servers[0]), Ok(vec![]));
        assert_eq!(names(&servers[2]), Ok(vec!["s1".into(), "s0".into()]));
        assert_eq!(
            names(&servers[CHAIN_LIMIT - 1]).unwrap().len(),
            CHAIN_LIMIT - 1
        );
        let error = names(&servers[CHAIN_LIMIT]).unwrap_err();
        assert!(error.to_string().contains("limited to 16"), "{error}");
    }

    /// Круг и пропавший промежуточный сервер замечаются до первого соединения.
    #[test]
    fn a_broken_way_is_noticed_before_any_connection() {
        let temp = TempStore::new();
        let servers = chain(&temp.store, 2);
        let mut looped = servers[0].clone();
        looped.jump_host_id = Some(servers[1].id.clone());
        let error = bastions_of(&looped, &temp.store).unwrap_err();
        assert!(error.to_string().contains("cycle"), "{error}");

        let mut orphan = servers[0].clone();
        orphan.jump_host_id = Some("nobody".into());
        let error = bastions_of(&orphan, &temp.store).unwrap_err();
        assert!(error.to_string().contains("no longer exists"), "{error}");
    }

    /// Профиль с входом через этого агента.
    #[cfg(unix)]
    fn agent_draft(
        name: &str,
        port: u16,
        kind: &str,
        agent: &ssh_agent::tests::FakeAgent,
    ) -> crate::models::ServerDraft {
        let key = ssh_agent::AgentKey {
            blob: ssh_agent::tests::blob(kind),
            name: "work".to_string(),
        };
        crate::storage::tests::server(json!({
            "name": name, "host": "127.0.0.1", "port": port, "authMethod": "agent",
            "agentKey": ssh_agent::public_line(&key), "agentPath": agent.path(),
        }))
    }

    /// Без ключа у агента до сервера дело не доходит: он посчитал бы вход
    /// неудачным. Хранилище паролей для такого входа не нужно.
    #[cfg(unix)]
    #[test]
    fn a_missing_key_is_found_out_before_the_server_is_called() {
        use crate::storage::tests::{save, TempStore};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let agent = ssh_agent::tests::FakeAgent::with_key(&ssh_agent::tests::blob("ssh-rsa"), None);
        let temp = TempStore::new();
        let step = |error: &AppError| {
            ConnectionFailure::of(error)
                .unwrap_or_else(|| panic!("{error}"))
                .step
        };

        let other = save(
            &temp.store,
            &agent_draft("web", port, "ssh-ed25519", &agent),
        );
        let error =
            SshClient::connect_with_cancellation(&other, &Cancellation::default(), &temp.store)
                .err()
                .unwrap();
        assert_eq!(step(&error), ConnectionStep::AgentKeyMissing);
        assert!(
            error.to_string().contains("SHA256:") && error.to_string().contains("work"),
            "{error}"
        );
        assert!(listener.accept().is_err());
        assert_eq!(
            step(&ensure_login_secrets(&other, &temp.store).unwrap_err()),
            ConnectionStep::AgentKeyMissing
        );

        let known = save(&temp.store, &agent_draft("ok", port, "ssh-rsa", &agent));
        assert_eq!(ensure_login_secrets(&known, &temp.store), Ok(()));
        // Проверяется каждый сервер пути, а не только конечный.
        let mut behind = agent_draft("behind", port, "ssh-rsa", &agent);
        behind.jump_host_id = Some(other.id);
        let behind = save(&temp.store, &behind);
        assert_eq!(
            step(&ensure_login_secrets(&behind, &temp.store).unwrap_err()),
            ConnectionStep::AgentKeyMissing
        );
        assert_eq!(agent.signatures_asked(), 0);
    }

    /// Без человека агента не спрашивают ни о чём, даже если он нужен только
    /// промежуточному серверу, а запертое хранилище замечают до звонка серверу.
    #[cfg(unix)]
    #[test]
    fn an_unattended_connection_asks_nobody() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let blob = ssh_agent::tests::blob("ssh-rsa");
        let agent = ssh_agent::tests::FakeAgent::with_key(&blob, None);
        let temp = TempStore::new();
        let answer = |profile: &ServerProfile| {
            SshClient::connect_unattended(profile, &Cancellation::default(), &temp.store)
                .err()
                .unwrap()
        };

        let gate = save(&temp.store, &agent_draft("gate", port, "ssh-rsa", &agent));
        assert_eq!(answer(&gate), AppError::NEEDS_PERSON);
        let behind = save(
            &temp.store,
            &server(json!({ "name": "behind", "jumpHostId": gate.id })),
        );
        assert_eq!(answer(&behind), AppError::NEEDS_PERSON);

        temp.store.unlock_credentials("master-password").unwrap();
        let locked = save(
            &temp.store,
            &server(json!({
                "name": "locked", "host": "127.0.0.1", "port": port, "password": "secret",
            })),
        );
        temp.store.credentials().lock();
        assert_eq!(answer(&locked), AppError::VAULT_LOCKED);
        assert!(listener.accept().is_err());
        assert_eq!(agent.signatures_asked(), 0);
    }
}
