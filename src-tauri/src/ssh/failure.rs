//! Почему не удалось подключиться: шаг, на котором всё прервалось, и чем входили.

use crate::models::{AuthMethod, ServerProfile};
use crate::ssh_agent;
use serde::{Deserialize, Serialize};
use ssh2::ErrorCode;
use std::io::ErrorKind;

/// Шаг, на котором подключение прервалось. Назначается по месту в коде и по
/// коду ошибки системы или libssh2, но никогда по тексту: текст приходит от
/// сервера и доверия не заслуживает.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ConnectionStep {
    /// Адрес по имени не найден.
    Resolve,
    /// Сервер отказал в соединении: порт закрыт.
    Refused,
    /// Сервер не ответил за отведённое время.
    Timeout,
    /// До сервера нет пути по сети.
    Unreachable,
    /// Соединение есть, но обмен ключами SSH не состоялся или прервался вход.
    Handshake,
    /// Сервер закрыл соединение до приветствия вскоре после отклонённого входа:
    /// вероятно, на время он не принимает соединений с этого адреса.
    Penalized,
    /// Сервер отклонил вход.
    Authentication,
    /// Файл ключа не прочитан или не расшифрован; до сервера дело не дошло.
    PrivateKey,
    /// В настройках сервера нет ни пароля, ни файла ключа: входить нечем.
    NoSecret,
    /// ssh-agent не отвечает, или его адреса нет.
    AgentUnavailable,
    /// Выбранного ключа у агента нет; запертый агент отвечает так же.
    AgentKeyMissing,
    /// Агент не подписал вход: отказал сам или запрос отклонил пользователь.
    AgentRefused,
    /// Агент не ответил на просьбу о подписи до конца срока.
    AgentSilent,
}

impl ConnectionStep {
    /// Дело в агенте: спрашивать его снова без пользователя нельзя.
    pub(crate) fn is_agent(self) -> bool {
        matches!(
            self,
            Self::AgentUnavailable | Self::AgentKeyMissing | Self::AgentRefused | Self::AgentSilent
        )
    }

    /// Повтор без пользователя не поможет, а навредить может: сервер считает
    /// неудачные входы, а агент каждый раз просит подтверждение.
    pub(crate) fn needs_user(self) -> bool {
        self.is_agent()
            || matches!(
                self,
                Self::Authentication | Self::Penalized | Self::PrivateKey | Self::NoSecret
            )
    }

    /// Считает ли такой вход неудачным сам сервер. Вход, брошенный без подписи
    /// агента, sshd засчитывает так же, как неверный пароль.
    pub(super) fn is_counted_by_server(self) -> bool {
        matches!(
            self,
            Self::Authentication | Self::AgentRefused | Self::AgentSilent
        )
    }
}

/// Причина, по которой не удалось подключиться. Интерфейс называет её на своём
/// языке по `step`, а `detail` показывает рядом как есть.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConnectionFailure {
    pub step: ConnectionStep,
    /// Сервер, на котором подключение прервалось: конечный или промежуточный.
    #[serde(default)]
    pub server_id: String,
    /// Имя сервера, на котором подключение прервалось: конечного или
    /// промежуточного.
    pub server: String,
    pub host: String,
    pub port: u16,
    /// Сообщение системы или сервера без изменений; пусто, если его нет.
    pub detail: String,
    /// Конечный сервер, если подключение прервалось на промежуточном.
    pub target: Option<String>,
    /// Причина одной английской строкой — для мест, где ошибка хранится
    /// текстом (состояние туннеля, отчёт файрвола), и для старых экранов.
    pub message: String,
    /// Чем входили, если сервер отклонил вход; на других шагах пусто.
    #[serde(default)]
    pub login: Option<Box<LoginAttempt>>,
    /// Сервер засчитал неудачный вход. Одного шага мало: агент может промолчать и
    /// до подключения, а способ, которого сервер не принимает, не пробуют.
    #[serde(default)]
    pub counted: bool,
}

/// Способ входа, который назвал сервер. Слова, которых приложение не знает,
/// сюда не попадают: текст сервера на экран не идёт.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum LoginKind {
    Password,
    /// Вопросы сервера; для входа по паролю годятся и они.
    KeyboardInteractive,
    PublicKey,
}

impl LoginKind {
    /// Способы входа из ответа сервера; `None`, если он ничего не назвал.
    pub(super) fn list(answer: &str) -> Option<Vec<Self>> {
        let known = |word: &str| match word.trim() {
            "password" => Some(Self::Password),
            "keyboard-interactive" => Some(Self::KeyboardInteractive),
            "publickey" => Some(Self::PublicKey),
            _ => None,
        };
        (!answer.trim().is_empty()).then(|| answer.split(',').filter_map(known).collect())
    }

    /// Годится ли способ входа из профиля. Если сервер способов не назвал, годится
    /// любой: узнать это можно только попыткой.
    pub(super) fn accept(method: &AuthMethod, offers: Option<&[Self]>) -> bool {
        let suits = |kind: &Self| match method {
            AuthMethod::Password => *kind != Self::PublicKey,
            AuthMethod::PrivateKey | AuthMethod::Agent => *kind == Self::PublicKey,
        };
        offers.is_none_or(|offers| offers.iter().any(suits))
    }
}

/// Отклонённая попытка входа. Пароля и фразы ключа здесь нет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LoginAttempt {
    /// Сервер, который отклонил вход: конечный или промежуточный.
    pub server_id: String,
    pub username: String,
    pub method: AuthMethod,
    /// Путь к файлу ключа или отпечаток и имя ключа у агента.
    pub key: Option<String>,
    /// Что сервер принимает; `None` — он не сказал.
    pub offers: Option<Vec<LoginKind>>,
    /// Сервер задал вопрос, на который приложение не отвечает: скорее всего,
    /// просит второй фактор, но так же выглядит и незнакомая просьба о пароле.
    pub second_factor: bool,
}

impl ConnectionFailure {
    /// Причина сбоя на сервере этого профиля.
    pub(crate) fn new(
        step: ConnectionStep,
        profile: &ServerProfile,
        detail: impl ToString,
    ) -> Self {
        let detail = detail.to_string();
        let subject = match step {
            ConnectionStep::Resolve => format!("Could not resolve {}", profile.host),
            ConnectionStep::Refused | ConnectionStep::Timeout | ConnectionStep::Unreachable => {
                format!("Could not reach {}", profile.host)
            }
            ConnectionStep::Handshake => format!("SSH handshake with {} failed", profile.host),
            ConnectionStep::Penalized => format!(
                "{} closes connections at once, probably because of the logins it rejected",
                profile.host
            ),
            ConnectionStep::Authentication => {
                format!("Authentication was rejected by {}", profile.name)
            }
            ConnectionStep::PrivateKey => {
                format!("The SSH private key for {} could not be used", profile.name)
            }
            ConnectionStep::NoSecret => {
                format!("No password or private key is stored for {}", profile.name)
            }
            ConnectionStep::AgentUnavailable => {
                format!("The SSH agent for {} is not available", profile.name)
            }
            ConnectionStep::AgentKeyMissing => {
                format!("The SSH agent has no key chosen for {}", profile.name)
            }
            ConnectionStep::AgentRefused => {
                format!("The SSH agent did not sign the login to {}", profile.name)
            }
            ConnectionStep::AgentSilent => {
                format!("The SSH agent did not answer in time for {}", profile.name)
            }
        };
        let message = if detail.is_empty() {
            subject
        } else {
            format!("{subject}: {detail}")
        };
        Self {
            step,
            server_id: profile.id.clone(),
            server: profile.name.clone(),
            host: profile.host.clone(),
            port: profile.port,
            detail,
            target: None,
            message,
            login: None,
            counted: false,
        }
    }

    /// Сервер отклонил вход, или начинать его незачем: способ не подходит.
    pub(super) fn rejected(
        profile: &ServerProfile,
        offers: Option<&[LoginKind]>,
        second_factor: bool,
        detail: impl ToString,
    ) -> Self {
        let key = match profile.auth_method {
            AuthMethod::Password => None,
            AuthMethod::PrivateKey => profile.key_path.clone(),
            AuthMethod::Agent => profile.agent_key.as_deref().map(ssh_agent::describe),
        };
        Self {
            login: Some(Box::new(LoginAttempt {
                server_id: profile.id.clone(),
                username: profile.username.clone(),
                method: profile.auth_method.clone(),
                key,
                offers: offers.map(<[LoginKind]>::to_vec),
                second_factor,
            })),
            ..Self::new(ConnectionStep::Authentication, profile, detail)
        }
    }

    /// Причина по ошибке libssh2 во время входа.
    pub(super) fn during_login(
        profile: &ServerProfile,
        offers: Option<&[LoginKind]>,
        error: &ssh2::Error,
    ) -> Self {
        match login_failure_step(error.code()) {
            ConnectionStep::Authentication => {
                Self::rejected(profile, offers, false, error.message())
            }
            step => Self::new(step, profile, error.message()),
        }
    }
}

/// Шаг сбоя по виду ошибки соединения; `None`, если вид ни о чём не говорит.
pub(super) fn connect_step(kind: ErrorKind) -> Option<ConnectionStep> {
    match kind {
        ErrorKind::ConnectionRefused => Some(ConnectionStep::Refused),
        ErrorKind::TimedOut => Some(ConnectionStep::Timeout),
        ErrorKind::HostUnreachable
        | ErrorKind::NetworkUnreachable
        | ErrorKind::NetworkDown
        | ErrorKind::AddrNotAvailable => Some(ConnectionStep::Unreachable),
        _ => None,
    }
}

/// Шаг сбоя рукопожатия. Соединение, закрытое вскоре после отклонённого входа,
/// объясняется им: сам сервер причины не называет. Так ведут себя и
/// `PerSourcePenalties` в OpenSSH 9.8 и новее, и `fail2ban`.
pub(super) fn handshake_failure_step(code: ErrorCode, rejected_recently: bool) -> ConnectionStep {
    // Коды из `libssh2.h`: нет приветствия, соединение закрыто при записи и чтении.
    const BANNER_RECV: i32 = -2;
    const SOCKET_SEND: i32 = -7;
    const SOCKET_DISCONNECT: i32 = -13;
    const SOCKET_RECV: i32 = -43;
    match code {
        ErrorCode::Session(BANNER_RECV | SOCKET_SEND | SOCKET_DISCONNECT | SOCKET_RECV)
            if rejected_recently =>
        {
            ConnectionStep::Penalized
        }
        _ => ConnectionStep::Handshake,
    }
}

/// Шаг сбоя входа по коду libssh2: файл ключа не прочитан или не расшифрован,
/// сервер замолчал, соединение оборвалось; всё остальное — отказ сервера.
///
/// Сообщение сервера о разрыве (`LIBSSH2_ERROR_SOCKET_DISCONNECT`) считается
/// отказом: так sshd отвечает, когда попытки входа исчерпаны, и повтор только
/// прибавил бы неудачных входов. Обрыв при входе по ключу libssh2 местами
/// сообщает тем же кодом, что и отказ, и отличить его нельзя.
pub(super) fn login_failure_step(code: ErrorCode) -> ConnectionStep {
    // Коды из `libssh2.h`.
    const SOCKET_SEND: i32 = -7;
    const TIMEOUT: i32 = -9;
    const FILE: i32 = -16;
    const SOCKET_TIMEOUT: i32 = -30;
    const SOCKET_RECV: i32 = -43;
    match code {
        ErrorCode::Session(FILE) => ConnectionStep::PrivateKey,
        ErrorCode::Session(TIMEOUT | SOCKET_TIMEOUT) => ConnectionStep::Timeout,
        ErrorCode::Session(SOCKET_SEND | SOCKET_RECV) => ConnectionStep::Handshake,
        _ => ConnectionStep::Authentication,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::app_error::Refusal;
    use crate::ssh::bastion;
    use crate::AppError;
    use serde_json::json;

    /// Профиль сервера для проверок причины сбоя.
    pub(in crate::ssh) fn failing_profile(name: &str) -> ServerProfile {
        serde_json::from_value(json!({
            "id": name, "name": name, "host": format!("{name}.example.net"), "port": 2222,
            "username": "root", "authMethod": "password", "tags": [], "notes": "",
            "favorite": false, "createdAt": "", "updatedAt": "",
        }))
        .unwrap()
    }

    /// У каждого шага свой код для интерфейса, и причина находится в ошибке
    /// целиком.
    #[test]
    fn every_step_of_a_failed_connection_has_its_code() {
        let profile = failing_profile("web");
        for (step, code) in [
            (ConnectionStep::Resolve, "resolve"),
            (ConnectionStep::Refused, "refused"),
            (ConnectionStep::Timeout, "timeout"),
            (ConnectionStep::Unreachable, "unreachable"),
            (ConnectionStep::Handshake, "handshake"),
            (ConnectionStep::Penalized, "penalized"),
            (ConnectionStep::Authentication, "authentication"),
            (ConnectionStep::PrivateKey, "privateKey"),
            (ConnectionStep::NoSecret, "noSecret"),
            (ConnectionStep::AgentUnavailable, "agentUnavailable"),
            (ConnectionStep::AgentKeyMissing, "agentKeyMissing"),
            (ConnectionStep::AgentRefused, "agentRefused"),
            (ConnectionStep::AgentSilent, "agentSilent"),
        ] {
            let error = AppError::from(ConnectionFailure::new(step, &profile, "detail"));
            let payload = serde_json::to_value(&error).unwrap();
            assert_eq!(payload["kind"], "connectionFailed");
            assert_eq!(payload["step"], code);
            assert_eq!(payload["server"], "web");
            assert_eq!(payload["host"], "web.example.net");
            assert_eq!(payload["port"], 2222);
            assert_eq!(payload["detail"], "detail");
            assert!(payload["target"].is_null());
            let failure = ConnectionFailure::of(&error).unwrap();
            assert_eq!(failure.step, step);
            assert!(failure.message.ends_with(": detail"), "{}", failure.message);
        }
        let silent = ConnectionFailure::new(ConnectionStep::Authentication, &profile, "");
        assert_eq!(silent.message, "Authentication was rejected by web");
    }

    /// Вид сбоя соединения берётся из кода ошибки системы; незнакомый вид
    /// кода не получает.
    #[test]
    fn the_kind_of_a_refused_connection_comes_from_the_system() {
        assert_eq!(
            connect_step(ErrorKind::ConnectionRefused),
            Some(ConnectionStep::Refused)
        );
        assert_eq!(
            connect_step(ErrorKind::TimedOut),
            Some(ConnectionStep::Timeout)
        );
        for kind in [
            ErrorKind::HostUnreachable,
            ErrorKind::NetworkUnreachable,
            ErrorKind::NetworkDown,
            ErrorKind::AddrNotAvailable,
        ] {
            assert_eq!(connect_step(kind), Some(ConnectionStep::Unreachable));
        }
        assert_eq!(connect_step(ErrorKind::PermissionDenied), None);
        assert_eq!(connect_step(ErrorKind::ConnectionReset), None);
    }

    /// О паузе сказано, только если вход недавно отклоняли и соединение закрыто:
    /// несовпавшие алгоритмы и молчание с ней не связаны.
    #[test]
    fn a_closed_connection_is_a_penalty_only_after_a_rejection() {
        for code in [-2, -7, -13, -43] {
            let step = |rejected| handshake_failure_step(ErrorCode::Session(code), rejected);
            assert_eq!(step(true), ConnectionStep::Penalized, "{code}");
            assert_eq!(step(false), ConnectionStep::Handshake, "{code}");
        }
        for code in [-5, -9, -30] {
            let step = handshake_failure_step(ErrorCode::Session(code), true);
            assert_eq!(step, ConnectionStep::Handshake, "{code}");
        }
    }

    /// Отказ сервера отличается кодом libssh2 от непрочитанного файла ключа и
    /// от связи, пропавшей посреди входа. Разрыв, о котором сервер сообщил
    /// сам, остаётся отказом: так sshd отвечает на исчерпанные попытки.
    #[test]
    fn only_an_answer_of_the_server_is_a_rejected_login() {
        for (code, step) in [
            (-16, ConnectionStep::PrivateKey),
            (-9, ConnectionStep::Timeout),
            (-30, ConnectionStep::Timeout),
            (-7, ConnectionStep::Handshake),
            (-43, ConnectionStep::Handshake),
            (-13, ConnectionStep::Authentication),
            (-18, ConnectionStep::Authentication),
            (-19, ConnectionStep::Authentication),
        ] {
            assert_eq!(login_failure_step(ErrorCode::Session(code)), step, "{code}");
        }
        assert_eq!(
            login_failure_step(ErrorCode::SFTP(16)),
            ConnectionStep::Authentication
        );
    }

    /// Способы входа берутся из ответа сервера кодами: незнакомые слова до
    /// интерфейса не доходят, а молчание сервера значит «неизвестно».
    #[test]
    fn login_kinds_are_known_words_only() {
        use LoginKind::{KeyboardInteractive, Password, PublicKey};
        assert_eq!(LoginKind::list(""), None);
        assert_eq!(
            LoginKind::list("publickey, password"),
            Some(vec![PublicKey, Password])
        );
        assert_eq!(
            LoginKind::list("gssapi-with-mic,<b>x</b>"),
            Some(Vec::new())
        );
        for method in [
            AuthMethod::Password,
            AuthMethod::PrivateKey,
            AuthMethod::Agent,
        ] {
            let by_key = method != AuthMethod::Password;
            assert!(LoginKind::accept(&method, None), "the server said nothing");
            assert!(!LoginKind::accept(&method, Some(&[])));
            assert_eq!(LoginKind::accept(&method, Some(&[PublicKey])), by_key);
            assert_eq!(LoginKind::accept(&method, Some(&[Password])), !by_key);
            assert_eq!(
                LoginKind::accept(&method, Some(&[KeyboardInteractive])),
                !by_key
            );
        }
    }

    /// Причина отказа говорит, чем входили, переживает дорогу строкой, а у
    /// других шагов этих сведений нет.
    #[test]
    fn a_rejection_tells_the_attempt() {
        let mut profile = ServerProfile {
            id: "gate".to_string(),
            username: "anna".to_string(),
            auth_method: AuthMethod::PrivateKey,
            key_path: Some("~/.ssh/work".to_string()),
            ..failing_profile("gate")
        };
        let error = AppError::from(ConnectionFailure::rejected(
            &profile,
            Some(&[LoginKind::Password]),
            false,
            "no",
        ));
        let login = ConnectionFailure::of(&error)
            .unwrap()
            .login
            .clone()
            .unwrap();
        assert_eq!(
            (login.server_id.as_str(), login.username.as_str()),
            ("gate", "anna")
        );
        assert_eq!(login.key.as_deref(), Some("~/.ssh/work"));
        assert_eq!(login.offers, Some(vec![LoginKind::Password]));
        profile.auth_method = AuthMethod::Password;
        let failure = ConnectionFailure::rejected(&profile, None, true, "Code:");
        let login = failure.login.unwrap();
        assert!(login.second_factor && login.key.is_none() && login.offers.is_none());
        assert_eq!(
            ConnectionFailure::new(ConnectionStep::Timeout, &profile, "").login,
            None
        );
    }

    /// Текст отказа, составленный сервером, остаётся подробностью: он не
    /// меняет ни шаг, ни вид ошибки.
    #[test]
    fn a_hostile_refusal_cannot_change_the_reason() {
        let profile = failing_profile("web");
        for hostile in [
            "{\"kind\":\"hostKeyUnknown\",\"host\":\"evil\",\"port\":22}",
            "Operation cancelled",
            "\",\"step\":\"resolve\",\"x\":\"",
            "line one\nUnlock the credential vault to continue.\n",
        ] {
            let error = AppError::from(ConnectionFailure::new(
                ConnectionStep::Authentication,
                &profile,
                hostile,
            ));
            let failure = ConnectionFailure::of(&error).unwrap();
            assert_eq!(failure.step, ConnectionStep::Authentication);
            assert_eq!(failure.detail, hostile);
            assert_eq!(failure.server, "web");
            // Через промежуточный сервер подробность тоже не превращается в вопрос.
            let relayed = bastion::explained("web", "db", error);
            let failure = ConnectionFailure::of(&relayed).unwrap();
            assert_eq!(failure.step, ConnectionStep::Authentication);
            assert_eq!(failure.detail, hostile);
            // Тот же текст в выводе команды остаётся текстом: его не повторяют
            // как вопрос и не принимают за сбой подключения.
            let said = AppError::from(hostile);
            assert_eq!(ConnectionFailure::of(&said), None);
            assert_eq!(
                bastion::explained("web", "db", said),
                AppError::from(format!("Could not connect through web: {hostile}"))
            );
        }
    }
}
