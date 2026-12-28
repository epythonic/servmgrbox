//! Вход на сервер, с которым уже согласованы ключи: паролем, ключом из файла или
//! подписью ssh-agent.
//!
//! Сервер считает неудачные входы и за них закрывает адрес на время. Поэтому
//! сначала узнаётся, что он принимает, и готовится всё нужное ([`Login`]), а
//! обращение к нему ровно одно, и засчитать неудачу он может только там.

use super::connect::{route_of, Attempt};
use super::failure::{login_failure_step, ConnectionFailure, ConnectionStep, LoginKind};
use super::operations::Cancellation;
use super::visit;
use crate::agent_login::{self, LoginFailure};
use crate::credentials::SecretKind;
use crate::dial::{note_login, Entry};
use crate::models::{AuthMethod, ServerProfile};
use crate::ssh_agent::{self, Agent, AgentFailure, Wait};
use crate::AppError;
use ssh2::{KeyboardInteractivePrompt, Prompt, Session};
use std::path::PathBuf;
use zeroize::Zeroizing;

/// Агент сервера и данные выбранного у него ключа.
pub(super) struct AgentKey {
    agent: Agent,
    key: Vec<u8>,
}

/// Находит агента этого сервера и проверяет, что выбранный ключ у него есть.
/// Подписи не просит.
pub(super) fn ready_agent(
    profile: &ServerProfile,
    cancellation: &Cancellation,
) -> Result<AgentKey, AppError> {
    let chosen = profile.agent_key.as_deref().and_then(ssh_agent::blob_of);
    let key = chosen.ok_or_else(|| nothing_to_log_in_with(profile))?;
    let wait = Wait {
        limit: ssh_agent::LIST_WAIT,
        cancellation: cancellation.clone(),
    };
    Agent::at(profile.agent_path.as_deref())
        .and_then(|agent| agent.ensure_key(&key, &wait).map(|()| agent))
        .map(|agent| AgentKey { agent, key })
        .map_err(|failure| agent_failure(profile, failure))
}

/// В настройках сервера нет того, чем он велит входить.
fn nothing_to_log_in_with(profile: &ServerProfile) -> AppError {
    ConnectionFailure::new(ConnectionStep::NoSecret, profile, "").into()
}

/// Ошибка подключения из отказа агента; отмена остаётся отменой.
fn agent_failure(profile: &ServerProfile, failure: AgentFailure) -> AppError {
    let (step, detail) = match failure {
        AgentFailure::Cancelled => return AppError::CANCELLED,
        AgentFailure::NoAddress => (
            ConnectionStep::AgentUnavailable,
            "SSH_AUTH_SOCK is not set".to_string(),
        ),
        AgentFailure::Unavailable(detail) => (ConnectionStep::AgentUnavailable, detail),
        AgentFailure::KeyMissing => (
            ConnectionStep::AgentKeyMissing,
            ssh_agent::describe(profile.agent_key.as_deref().unwrap_or_default()),
        ),
        AgentFailure::Refused(detail) => (ConnectionStep::AgentRefused, detail),
        AgentFailure::Silent(_) => (ConnectionStep::AgentSilent, String::new()),
    };
    ConnectionFailure::new(step, profile, detail).into()
}

/// Входит на сервер способом из его профиля. Другого способа без пользователя не
/// пробует. `agent` нужен только входу через агент.
///
/// Неудача, которую сервер засчитал, запоминается: за несколько таких он
/// закрывает адрес на время.
pub(super) fn login(
    session: &Session,
    profile: &ServerProfile,
    attempt: &Attempt<'_>,
    agent: Option<&AgentKey>,
) -> Result<(), AppError> {
    let offers = ask_login_kinds(session, profile)?;
    let offers = offers.as_deref();
    // Сервер, у которого входить незачем, впустил уже после вопроса.
    if !session.authenticated() {
        let login = Login::prepare(profile, attempt, agent, offers)?;
        login
            .perform(session, profile, offers)
            .map_err(|error| counted(error, profile, attempt))?;
    }
    note_login(route_of(profile), false);
    Ok(())
}

/// Отмечает неудачу, которую засчитал сервер.
fn counted(error: AppError, profile: &ServerProfile, attempt: &Attempt<'_>) -> AppError {
    match error {
        AppError::ConnectionFailed(mut failure)
            if !attempt.is_cut(profile) && failure.step.is_counted_by_server() =>
        {
            note_login(route_of(profile), true);
            failure.counted = true;
            AppError::ConnectionFailed(failure)
        }
        error => {
            // Отмена во время входа бывает только при ожидании агента, а вход,
            // брошенный без подписи, сервер считает неудачным.
            if error.is_cancelled() {
                note_login(route_of(profile), true);
            }
            error
        }
    }
}

/// Спрашивает, чем на сервер можно войти. Вопрос обязан быть первым запросом
/// входа в соединении: тогда OpenSSH не засчитывает его неудачей. Сервер, у
/// которого входить незачем, после вопроса уже впустил. `None` — он не сказал.
fn ask_login_kinds(
    session: &Session,
    profile: &ServerProfile,
) -> Result<Option<Vec<LoginKind>>, AppError> {
    match session.auth_methods(&profile.username) {
        Ok(answer) => Ok(LoginKind::list(answer)),
        Err(error) => still_connected(&error, profile).map(|_| None),
    }
}

/// Слова отказа, если сервер ответил отказом. Ошибка — связь с ним пропала:
/// входить по ней дальше — ждать ещё один срок.
fn still_connected(error: &ssh2::Error, profile: &ServerProfile) -> Result<String, AppError> {
    match login_failure_step(error.code()) {
        step @ (ConnectionStep::Timeout | ConnectionStep::Handshake) => {
            Err(ConnectionFailure::new(step, profile, error.message()).into())
        }
        _ => Ok(error.message().to_string()),
    }
}

/// Вход, для которого всё готово: осталось обратиться к серверу.
enum Login<'a> {
    Password(Zeroizing<String>),
    KeyFile {
        path: PathBuf,
        passphrase: Option<Zeroizing<String>>,
    },
    Agent {
        key: &'a AgentKey,
        wait: Wait,
    },
}

impl<'a> Login<'a> {
    /// Готовит вход. Ошибка — до сервера дело не дошло, и неудачей он этого не
    /// считает.
    fn prepare(
        profile: &ServerProfile,
        attempt: &Attempt<'_>,
        agent: Option<&'a AgentKey>,
        offers: Option<&[LoginKind]>,
    ) -> Result<Self, AppError> {
        let nothing = || nothing_to_log_in_with(profile);
        let secret = |kind| attempt.store.get_secret(&profile.id, kind);
        // Сервер засчитал бы неудачу, а удаться такой вход не может.
        if !LoginKind::accept(&profile.auth_method, offers) {
            return Err(ConnectionFailure::rejected(profile, offers, false, "").into());
        }
        match profile.auth_method {
            AuthMethod::Password => secret(SecretKind::Password)?
                .map(Self::Password)
                .ok_or_else(nothing),
            AuthMethod::PrivateKey => {
                let path = expand_path(profile.key_path.as_deref().ok_or_else(nothing)?);
                // Файл открывается заранее, чтобы причину назвала система:
                // libssh2 о ненайденном и о закрытом файле говорит одно и то же.
                std::fs::File::open(&path).map_err(|error| {
                    let detail = format!("{}: {error}", path.display());
                    ConnectionFailure::new(ConnectionStep::PrivateKey, profile, detail)
                })?;
                let passphrase = secret(SecretKind::KeyPassphrase)?;
                Ok(Self::KeyFile { path, passphrase })
            }
            AuthMethod::Agent => {
                let key = agent.ok_or_else(nothing)?;
                let limit = match (attempt.watch, attempt.entry) {
                    (Some(watch), _) => watch.sign_wait(),
                    (None, Entry::Fresh) => ssh_agent::SIGN_WAIT,
                    (None, Entry::Again(_)) => ssh_agent::CHECK_WAIT,
                };
                // Подтвердить подпись пользователь не успел бы, а брошенный вход
                // сервер посчитал бы неудачей.
                if attempt.watch.is_some() && limit < visit::SHORTEST_SIGN_WAIT {
                    return Err(visit::too_slow(profile).into());
                }
                let cancellation = attempt.cancellation.clone();
                let wait = Wait {
                    limit,
                    cancellation,
                };
                Ok(Self::Agent { key, wait })
            }
        }
    }

    /// Входит. Отказ сервера, негодный файл ключа, отказ агента и связь, пропавшая
    /// посреди входа, — причины со своими шагами.
    fn perform(
        self,
        session: &Session,
        profile: &ServerProfile,
        offers: Option<&[LoginKind]>,
    ) -> Result<(), AppError> {
        let username = profile.username.as_str();
        let refused = |error: &ssh2::Error| -> AppError {
            ConnectionFailure::during_login(profile, offers, error).into()
        };
        match self {
            Self::Password(password) => with_password(session, profile, &password, offers)?,
            Self::KeyFile { path, passphrase } => {
                let passphrase = passphrase.as_ref().map(|text| text.as_str());
                session
                    .userauth_pubkey_file(username, None, &path, passphrase)
                    .map_err(|error| refused(&error))?;
            }
            Self::Agent { key, wait } => {
                agent_login::login(session, username, &key.key, &key.agent, &wait).map_err(
                    |failure| match failure {
                        LoginFailure::Agent(failure) => agent_failure(profile, failure),
                        LoginFailure::Server(error) => refused(&error),
                    },
                )?;
            }
        }
        if session.authenticated() {
            return Ok(());
        }
        Err(ConnectionFailure::rejected(profile, offers, false, "").into())
    }
}

/// Входит паролем: как паролем и, если не вышло, ответом на вопросы сервера.
/// Второе нужно и тогда, когда пароль верен, но за ним следует второй фактор:
/// иначе о нём не узнать.
fn with_password(
    session: &Session,
    profile: &ServerProfile,
    password: &str,
    offers: Option<&[LoginKind]>,
) -> Result<(), AppError> {
    let takes = |kind| offers.is_none_or(|offers| offers.contains(&kind));
    let mut refusals = Vec::new();
    if takes(LoginKind::Password) {
        match session.userauth_password(&profile.username, password) {
            Ok(()) => return Ok(()),
            Err(error) => refusals.push(("password", still_connected(&error, profile)?)),
        }
    }
    let mut answers = PasswordAnswers::new(password);
    if takes(LoginKind::KeyboardInteractive) {
        match session.userauth_keyboard_interactive(&profile.username, &mut answers) {
            Ok(()) => return Ok(()),
            Err(error) => {
                refusals.push(("keyboard-interactive", still_connected(&error, profile)?))
            }
        }
    }
    let (second_factor, detail) = match answers.unanswered {
        Some(question) => (true, question),
        None => (false, one_reason(&refusals)),
    };
    Err(ConnectionFailure::rejected(profile, offers, second_factor, detail).into())
}

/// Одна причина из ответов на каждый способ; одинаковые слова не повторяются.
fn one_reason(refusals: &[(&str, String)]) -> String {
    match refusals {
        [] => String::new(),
        [(_, first), rest @ ..] if rest.iter().all(|(_, words)| words == first) => first.clone(),
        _ => {
            let told: Vec<String> = refusals
                .iter()
                .map(|(kind, words)| format!("{kind} attempt: {words}"))
                .collect();
            told.join("; ")
        }
    }
}

/// Ответы на вопросы сервера, когда известен только пароль.
struct PasswordAnswers<'a> {
    password: &'a str,
    /// Вопрос, на который ответили паролем: пароль отдаётся один раз.
    answered: Option<String>,
    /// Первый вопрос, ответа на который нет: обычно это второй фактор.
    unanswered: Option<String>,
}

impl<'a> PasswordAnswers<'a> {
    /// Ответы, которых ещё не просили.
    fn new(password: &'a str) -> Self {
        Self {
            password,
            answered: None,
            unanswered: None,
        }
    }

    /// Отвечает на вопрос. `echo` — сервер разрешает показывать ответ на экране.
    fn answer(&mut self, question: &str, echo: bool) -> String {
        let question = question.trim();
        match &self.answered {
            None if !echo && asks_for_password(question) => {
                self.answered = Some(question.to_string());
                return self.password.to_string();
            }
            // Тот же вопрос снова значит, что пароль не подошёл, а не второй фактор.
            Some(answered) if answered == question => {}
            _ => {
                let named = if question.is_empty() {
                    "secondary challenge"
                } else {
                    question
                };
                self.unanswered.get_or_insert_with(|| named.to_string());
            }
        }
        String::new()
    }
}

impl KeyboardInteractivePrompt for PasswordAnswers<'_> {
    fn prompt<'b>(
        &mut self,
        _username: &str,
        _instructions: &str,
        prompts: &[Prompt<'b>],
    ) -> Vec<String> {
        prompts
            .iter()
            .map(|prompt| self.answer(&prompt.text, prompt.echo))
            .collect()
    }
}

/// Просят ли пароль, а не одноразовый код. Слова сверяются целиком: в вопросе
/// бывает имя пользователя или сервера, и `otp` внутри `hotpoint` ничего не
/// значит.
fn asks_for_password(question: &str) -> bool {
    /// Слова, с которыми просят второй фактор.
    const SECOND_FACTOR: [&str; 11] = [
        "verification",
        "passcode",
        "otp",
        "totp",
        "one-time",
        "one time",
        "onetime",
        "token",
        "authenticator",
        "duo",
        "yubikey",
    ];
    let question = question.trim().to_lowercase();
    question.is_empty()
        || question == ":"
        || question.contains("password")
            && !SECOND_FACTOR
                .iter()
                .any(|words| has_words(&question, words))
}

/// Стоят ли в тексте эти слова сами по себе, а не внутри других.
fn has_words(text: &str, words: &str) -> bool {
    text.match_indices(words).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + words.len()..].chars().next();
        !before.into_iter().chain(after).any(char::is_alphanumeric)
    })
}

/// Путь на этом компьютере, в котором `~/` в начале заменено домашней папкой.
pub(crate) fn expand_path(value: &str) -> PathBuf {
    match (value.strip_prefix("~/"), dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответы на вопросы сервера по порядку и то, что осталось без ответа.
    fn answers(questions: &[&str]) -> (Vec<String>, Option<String>) {
        let mut answers = PasswordAnswers::new("secret");
        let given = questions
            .iter()
            .map(|question| answers.answer(question, false))
            .collect();
        (given, answers.unanswered)
    }

    /// Пароль отдаётся только на просьбу о пароле, в том числе безымянную.
    #[test]
    fn the_password_is_given_only_when_it_is_asked_for() {
        for question in [
            "Password: ",
            "(root@web) Password:",
            "root@hotpoint's password: ",
            "Password for duomo: ",
            "admin@web-one's password: ",
            "(one@time-machine) Password:",
            "",
            " : ",
        ] {
            assert_eq!(
                answers(&[question]),
                (vec!["secret".into()], None),
                "{question:?}"
            );
        }
        for question in [
            "Verification code: ",
            "One-time password (OATH) for `root': ",
            "One-time password: ",
            "Enter one time password:",
            "Password + OTP: ",
            "Enter your token password:",
            "Duo two-factor login, password or passcode:",
            "YubiKey for `root': ",
            "Are you sure?",
        ] {
            let unanswered = Some(question.trim().to_string());
            assert_eq!(answers(&[question]), (vec![String::new()], unanswered));
        }
        // Ответ, который виден на экране, паролем не бывает.
        assert_eq!(PasswordAnswers::new("secret").answer("Password:", true), "");
    }

    /// Вопрос после пароля — второй фактор, а повторный вопрос о пароле — нет.
    #[test]
    fn a_question_after_the_password_is_a_second_factor() {
        let (given, unanswered) = answers(&["Password:", "Verification code:", "Code 2:"]);
        assert_eq!(given, ["secret", "", ""]);
        assert_eq!(unanswered.as_deref(), Some("Verification code:"));
        assert_eq!(
            answers(&["Password:", ""]).1.as_deref(),
            Some("secondary challenge")
        );
        let (given, unanswered) = answers(&["Password: ", "Password: "]);
        assert_eq!((given[1].as_str(), unanswered), ("", None));
        // Другая просьба о пароле — например, о новом вместо просроченного.
        let asked = answers(&["Current password:", "New password:"]).1;
        assert_eq!(asked.as_deref(), Some("New password:"));
    }

    /// Одинаковые ответы на оба способа не повторяются.
    #[test]
    fn refusals_become_one_reason() {
        let said = |words: &[&str]| {
            let kinds = ["password", "keyboard-interactive"];
            let refusals: Vec<_> = kinds
                .into_iter()
                .zip(words.iter().map(|words| words.to_string()))
                .collect();
            one_reason(&refusals)
        };
        assert_eq!(said(&[]), "");
        assert_eq!(said(&["denied"]), "denied");
        assert_eq!(said(&["denied", "denied"]), "denied");
        assert_eq!(
            said(&["denied", "no answer"]),
            "password attempt: denied; keyboard-interactive attempt: no answer"
        );
    }

    /// Домашняя папка подставляется только вместо `~/`.
    #[test]
    fn only_a_leading_tilde_means_the_home_folder() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_path("~/.ssh/id"), home.join(".ssh/id"));
        for same in ["/etc/ssh", "~root/.ssh", "a/~/b", "~"] {
            assert_eq!(expand_path(same), PathBuf::from(same));
        }
    }
}

#[cfg(test)]
mod live_tests;
