//! Переход сервера с пароля на SSH-ключ: ключ выбран или создан, его открытая
//! половина записана на сервер, вход по нему проверен, и только тогда меняются
//! настройки сервера.
//!
//! Модуль стоит над `authorized_keys.rs` и `servers.rs`: файл ключей правит только
//! первый, настройки сервера пишет только второй. Порядок шагов и уборка за собой —
//! в `order.rs`, выбор ключа и его фраза — в `keys.rs`.

mod keys;
#[cfg(all(test, unix))]
mod live_tests;
mod order;

pub(crate) use keys::{create, list, LoginKeyChoice, LoginKeyFile};

use crate::app_error::Refusal as _;
use crate::authorized_keys::{self, Hindrance, KeyAddResult, KeyObstacle, SshdSettings};
use crate::key_login_failure::{KeyLoginFailure, KeyLoginReason};
use crate::models::{AuthMethod, ServerProfile};
use crate::script_output::new_mark;
use crate::server_call::ServerCall;
use crate::servers::{self, ServerSaveResult};
use crate::ssh::{
    ensure_login_secrets, profile_key, with_client, ConnectionFailure, ConnectionStep, Limits,
    SshClient,
};
use crate::storage::Store;
use crate::AppError;
use keys::Login;
use order::Steps;

/// Предел ответа на проверочную команду: оболочка входа может поздороваться.
const ANSWER_LIMIT: usize = 64 * 1024;

/// Переводит сервер на этот ключ. `settings` — настройки sshd, если они известны.
///
/// Ошибка значит, что вход остался по паролю; что при этом могло остаться на
/// сервере, говорит `KeyLoginFailure::left`. Соединения, которые названы в
/// ответе, закрывает вызывающий.
pub(crate) fn switch(
    call: &ServerCall,
    choice: &LoginKeyChoice,
    settings: Option<&SshdSettings>,
) -> Result<ServerSaveResult, AppError> {
    let profile = call.store.get_server(&call.server_id)?;
    if profile.auth_method != AuthMethod::Password {
        return Err(KeyLoginFailure::new(KeyLoginReason::SettingsChanged, "").into());
    }
    move_to(
        call,
        &keys::prepare(&call.store, &profile, choice)?,
        settings,
    )
}

/// Переводит сервер на подготовленный вход.
fn move_to(
    call: &ServerCall,
    login: &Login,
    settings: Option<&SshdSettings>,
) -> Result<ServerSaveResult, AppError> {
    let store = &call.store;
    // Всё, о чём пришлось бы спрашивать, спрашивается до первого изменения.
    if login.phrase.is_some() {
        store.credentials().ensure_open()?;
    }
    ensure_login_secrets(&login.profile, store)?;
    with_client(call, |client, current| {
        order::run(&mut Switch {
            client,
            store,
            current,
            login,
            settings,
            key_file: String::new(),
            suspected: None,
        })
    })
}

/// Переход на настоящем сервере по открытому соединению.
struct Switch<'a> {
    client: &'a mut SshClient,
    store: &'a Store,
    /// Настройки, с которыми открыто соединение.
    current: &'a ServerProfile,
    login: &'a Login,
    settings: Option<&'a SshdSettings>,
    /// Файл ключей на сервере; известен после `foresee`.
    key_file: String,
    /// Помеха при обычных настройках сервера: ею объясняют неудачный вход.
    suspected: Option<KeyObstacle>,
}

impl Steps for Switch<'_> {
    fn foresee(&mut self) -> Result<(), AppError> {
        // Между подготовкой и соединением настройки могли сохранить заново.
        let before = ServerProfile {
            auth_method: AuthMethod::Password,
            key_path: self.current.key_path.clone(),
            agent_key: self.current.agent_key.clone(),
            agent_path: self.current.agent_path.clone(),
            ..self.login.profile.clone()
        };
        if profile_key(&before) != profile_key(self.current) {
            return Err(KeyLoginFailure::new(KeyLoginReason::SettingsChanged, "").into());
        }
        let prospect = authorized_keys::foresee(self.client, &self.login.line, self.settings)?;
        self.key_file = prospect.file;
        self.suspected = prospect.suspected;
        prospect
            .hindrance
            .map_or(Ok(()), |hindrance| Err(refused(hindrance).into()))
    }

    fn add(&mut self) -> Result<KeyAddResult, AppError> {
        self.client.cancellation_token().check()?;
        let added = authorized_keys::add_over(self.client, &self.login.line)?;
        // Дальше отмена ничего не прерывает: она оставила бы на сервере строку, о
        // которой никто не сказал бы.
        self.client.mark_committed();
        self.client.clear_cancellation();
        Ok(added)
    }

    fn log_in(&mut self) -> Result<(), AppError> {
        let phrase = self.login.phrase.as_ref();
        let mut fresh = self
            .client
            .check_login(&self.login.profile, phrase, self.store)
            .map_err(|error| self.not_let_in(error))?;
        let answer = runs_commands(&mut fresh);
        fresh.disconnect();
        answer
    }

    fn save(&mut self) -> Result<ServerSaveResult, AppError> {
        servers::change_login(self.store, &self.login.profile, self.login.phrase.as_ref()).map_err(
            |error| {
                if error.is_question() {
                    return error;
                }
                KeyLoginFailure::new(KeyLoginReason::NotSaved, error).into()
            },
        )
    }

    fn take_back(&mut self, id: &str) -> Result<(), AppError> {
        authorized_keys::take_back(self.client, id)
    }

    fn key_file(&self) -> String {
        self.key_file.clone()
    }
}

impl Switch<'_> {
    /// Почему по новому ключу не вошли. Вопросы приложения остаются собой.
    fn not_let_in(&self, error: AppError) -> AppError {
        if error.is_question() {
            return error;
        }
        let connection = ConnectionFailure::of(&error).cloned();
        let detail = match &connection {
            Some(_) => String::new(),
            None => error.to_string(),
        };
        // Помеху называют только при отказе сервера: пропавшую сеть она не объяснит.
        let refused = connection
            .as_ref()
            .is_some_and(|failure| failure.step == ConnectionStep::Authentication);
        KeyLoginFailure {
            obstacle: self.suspected.clone().filter(|_| refused),
            connection,
            ..KeyLoginFailure::new(KeyLoginReason::LoginFailed, detail)
        }
        .into()
    }
}

/// Отказ из-за помехи, известной заранее.
fn refused(hindrance: Hindrance) -> KeyLoginFailure {
    let because = |reason| KeyLoginFailure::new(reason, "");
    match hindrance {
        Hindrance::Obstacle(obstacle) => KeyLoginFailure {
            obstacle: Some(obstacle),
            ..because(KeyLoginReason::Obstacle)
        },
        Hindrance::NeedsMore => because(KeyLoginReason::NeedsMore),
        Hindrance::Unfit(verdict) => KeyLoginFailure {
            verdict: Some(verdict),
            ..because(KeyLoginReason::Unfit)
        },
        Hindrance::Restricted(verdict) => KeyLoginFailure {
            verdict: Some(verdict),
            ..because(KeyLoginReason::Restricted)
        },
    }
}

/// Выполняет ли сервер команды на этом соединении: одного входа мало, ключ с
/// единственной командой входит, а работать с ним нельзя.
fn runs_commands(fresh: &mut SshClient) -> Result<(), AppError> {
    let mark = new_mark();
    let answer = fresh.exec_within(&format!("echo {mark}"), Limits::of_output(ANSWER_LIMIT));
    let detail = match answer {
        // Оболочка входа могла поздороваться, поэтому метка ищется среди строк.
        Ok(output) if output.stdout.lines().any(|line| line.trim() == mark) => return Ok(()),
        Ok(output) => output.stderr,
        Err(error) => error.to_string(),
    };
    Err(KeyLoginFailure::new(KeyLoginReason::NoShell, detail).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::private_keys::tests::Folder;
    use crate::storage::tests::{save, server, TempStore};
    use serde_json::json;

    /// Мастер-пароль спрашивают, пока до сервера дело ещё не дошло: адреса с таким
    /// именем нет, и любое обращение к нему кончилось бы другой ошибкой.
    #[test]
    fn a_locked_vault_is_asked_about_before_the_server() {
        let temp = TempStore::new();
        let unlock = || temp.store.unlock_credentials("master-password-for-tests");
        unlock().unwrap();
        let fields = json!({ "host": "nowhere.invalid", "password": "login" });
        let server = save(&temp.store, &server(fields));
        let folder = Folder::new();
        folder.keygen("plain", &["-t", "ed25519", "-N", ""]);
        folder.keygen("locked", &["-t", "ed25519", "-N", "right words"]);
        let call = ServerCall::new(&temp.store, &server.id);
        let refusal = |name: &str, phrase: Option<&str>| {
            let choice = LoginKeyChoice::File {
                path: folder.0.join(name).to_string_lossy().into_owned(),
                phrase: phrase.map(|text| text.to_string().into()),
            };
            switch(&call, &choice, None).unwrap_err()
        };
        temp.store.credentials().lock();
        assert_eq!(refusal("plain", None), AppError::VAULT_LOCKED);
        // Этой фразы нет ни у одного сервера: нужна она сама, а не мастер-пароль.
        let error = refusal("locked", None);
        let reason = KeyLoginFailure::of(&error).map(|failure| failure.reason);
        assert_eq!(reason, Some(KeyLoginReason::PhraseNeeded));
        assert_eq!(
            refusal("locked", Some("right words")),
            AppError::VAULT_LOCKED
        );
        unlock().unwrap();
        let error = refusal("plain", None);
        assert!(ConnectionFailure::of(&error).is_some(), "{error}");
        let now = temp.store.get_server(&server.id).unwrap();
        assert_eq!(now.auth_method, AuthMethod::Password);
    }
}
