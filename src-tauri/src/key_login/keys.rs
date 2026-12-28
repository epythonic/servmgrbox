//! Каким ключом перейти: ключи этого компьютера, создание нового, фраза и то, чем
//! станут настройки сервера. К серверам здесь не обращаются.

use crate::credentials::{Secret, SecretKind};
use crate::key_login_failure::{KeyLoginFailure, KeyLoginReason};
use crate::known_hosts::fingerprint;
use crate::local_path::expand_home;
use crate::models::{AuthMethod, ServerProfile};
use crate::private_keys::{self, KeyFileState, PhraseCheck, SshKey};
use crate::ssh_agent::blob_of;
use crate::storage::Store;
use crate::AppError;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Можно ли перейти на ключ из файла и что для этого нужно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LoginKeyState {
    Ready,
    /// Ключ защищён фразой, и её надо ввести.
    NeedsPhrase,
    /// Фраза сохранена у другого сервера с этим же ключом.
    PhraseSaved,
    /// Хранилище паролей заперто: сохранена ли фраза, неизвестно.
    PhraseUnknown,
    /// Открытой половины нет ни в файле, ни рядом с ним: класть на сервер нечего.
    NoPublicHalf,
    /// Файл старого вида с фразой: проверить её заранее нечем.
    OldFormat,
}

/// Ключ из `~/.ssh` для перехода. Содержимого закрытой половины в нём нет.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginKeyFile {
    pub path: String,
    pub name: String,
    /// Тип ключа так, как его называет OpenSSH; `None`, если файл его не говорит.
    pub algorithm: Option<String>,
    /// Отпечаток открытой половины, если она известна.
    pub fingerprint: Option<String>,
    pub state: LoginKeyState,
}

/// Ключ, который выбрал пользователь.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LoginKeyChoice {
    File {
        path: String,
        /// Фраза, если её ввели.
        phrase: Option<Secret>,
    },
    /// Ключ системного агента: его открытая половина строкой.
    Agent { public_key: String },
}

/// Вход, на который переводят сервер.
#[derive(Debug)]
pub(super) struct Login {
    /// Настройки сервера с новым способом входа. Ещё не сохранены.
    pub profile: ServerProfile,
    /// Фраза, которую предстоит сохранить у этого сервера.
    pub phrase: Option<Secret>,
    /// Строка для файла ключей на сервере.
    pub line: String,
}

/// Отказ, которому хватает причины.
fn refuse(reason: KeyLoginReason) -> AppError {
    KeyLoginFailure::new(reason, "").into()
}

/// Ключи из этой папки по имени, в том числе те, которыми перейти нельзя.
pub(crate) fn list(
    store: &Store,
    server_id: &str,
    ssh_dir: &Path,
) -> Result<Vec<LoginKeyFile>, AppError> {
    private_keys::list(ssh_dir)
        .into_iter()
        .map(|key| describe(store, server_id, key))
        .collect()
}

/// Что известно о ключе из файла.
fn describe(store: &Store, server_id: &str, key: SshKey) -> Result<LoginKeyFile, AppError> {
    let path = Path::new(&key.path);
    let half = private_keys::public_half(path);
    let state = if key.encrypted && !private_keys::can_check_phrase(path) {
        LoginKeyState::OldFormat
    } else if half.is_none() {
        LoginKeyState::NoPublicHalf
    } else if key.encrypted {
        match saved_phrase(store, server_id, path) {
            Ok(Some(_)) => LoginKeyState::PhraseSaved,
            Ok(None) => LoginKeyState::NeedsPhrase,
            Err(error) if error.needs_master_password() => LoginKeyState::PhraseUnknown,
            Err(error) => return Err(error),
        }
    } else {
        LoginKeyState::Ready
    };
    Ok(LoginKeyFile {
        fingerprint: half.as_deref().map(fingerprint),
        path: key.path,
        name: key.name,
        algorithm: key.algorithm,
        state,
    })
}

/// Создаёт ключ в этой папке. Без фразы — только по явному выбору пользователя:
/// пустая строка выбором не считается.
pub(crate) fn create(ssh_dir: &Path, phrase: Option<&Secret>) -> Result<LoginKeyFile, AppError> {
    if phrase.is_some_and(|phrase| phrase.is_empty()) {
        return Err(refuse(KeyLoginReason::PhraseNeeded));
    }
    let today = Local::now().date_naive();
    let path = private_keys::create(ssh_dir, phrase.map(|phrase| &**phrase), today)
        .map_err(|error| KeyLoginFailure::new(KeyLoginReason::NotCreated, error))?;
    Ok(LoginKeyFile {
        name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        algorithm: private_keys::inspect(&path).algorithm,
        fingerprint: private_keys::public_half(&path).as_deref().map(fingerprint),
        state: match phrase {
            Some(_) => LoginKeyState::NeedsPhrase,
            None => LoginKeyState::Ready,
        },
        path: path.to_string_lossy().into_owned(),
    })
}

/// Тот ли это файл, если путь к нему записан в настройках сервера так: один и тот же
/// пишут и целиком, и через `~`.
fn leads_to(written: Option<&str>, path: &Path) -> bool {
    written.is_some_and(|written| expand_home(written) == path)
}

/// Фраза к этому файлу, сохранённая у любого сервера с ним же. Устаревшая
/// пропускается. Ошибка — хранилище заперто.
fn saved_phrase(store: &Store, server_id: &str, path: &Path) -> Result<Option<Secret>, AppError> {
    let credentials = store.credentials();
    // Настройки самого сервера путь не помнят, если он уже был на ключе и вернулся
    // к паролю, а фраза осталась.
    let own = credentials
        .saved(server_id)
        .is_some_and(|saved| saved.key_passphrase)
        .then(|| server_id.to_string());
    let others = store
        .list_servers()?
        .into_iter()
        .filter(|server| server.auth_method == AuthMethod::PrivateKey)
        .filter(|server| leads_to(server.key_path.as_deref(), path))
        .map(|server| server.id);
    let mut tried: Vec<Secret> = Vec::new();
    for id in others.chain(own) {
        let Some(phrase) = store.get_secret(&id, SecretKind::KeyPassphrase)? else {
            continue;
        };
        let phrase = Secret::from(phrase);
        // Проверка нарочно медленная, а у серверов фраза обычно одна.
        if tried.contains(&phrase) {
            continue;
        }
        if private_keys::fits(path, &phrase) == PhraseCheck::Fits {
            return Ok(Some(phrase));
        }
        tried.push(phrase);
    }
    Ok(None)
}

/// Готовит вход выбранным ключом. Ошибка — ключ не годится или к нему нет фразы;
/// ни сервер, ни настройки ещё не тронуты.
pub(super) fn prepare(
    store: &Store,
    server: &ServerProfile,
    choice: &LoginKeyChoice,
) -> Result<Login, AppError> {
    match choice {
        LoginKeyChoice::File { path, phrase } => {
            let file = expand_home(path);
            let entered = phrase.as_ref().filter(|phrase| !phrase.is_empty());
            let phrase = match private_keys::inspect(&file).state {
                KeyFileState::Ready => None,
                KeyFileState::Encrypted => Some(phrase_for(store, &server.id, &file, entered)?),
                _ => return Err(refuse(KeyLoginReason::NoKey)),
            };
            Ok(Login {
                line: private_keys::public_line(&file)
                    .ok_or_else(|| refuse(KeyLoginReason::NoPublicHalf))?,
                profile: ServerProfile {
                    auth_method: AuthMethod::PrivateKey,
                    key_path: Some(path.clone()),
                    agent_key: None,
                    agent_path: None,
                    ..server.clone()
                },
                phrase,
            })
        }
        LoginKeyChoice::Agent { public_key } => {
            if blob_of(public_key).is_none() {
                return Err(refuse(KeyLoginReason::NoKey));
            }
            Ok(Login {
                line: public_key.clone(),
                profile: ServerProfile {
                    auth_method: AuthMethod::Agent,
                    key_path: None,
                    agent_key: Some(public_key.clone()),
                    agent_path: None,
                    ..server.clone()
                },
                phrase: None,
            })
        }
    }
}

/// Фраза, которая точно открывает ключ: введённая или сохранённая раньше.
fn phrase_for(
    store: &Store,
    server_id: &str,
    path: &Path,
    entered: Option<&Secret>,
) -> Result<Secret, AppError> {
    if !private_keys::can_check_phrase(path) {
        return Err(refuse(KeyLoginReason::OldFormat));
    }
    let Some(entered) = entered else {
        return saved_phrase(store, server_id, path)?
            .ok_or_else(|| refuse(KeyLoginReason::PhraseNeeded));
    };
    match private_keys::fits(path, entered) {
        PhraseCheck::Fits => Ok(entered.clone()),
        PhraseCheck::Wrong => Err(refuse(KeyLoginReason::PhraseWrong)),
        PhraseCheck::Unknown => Err(refuse(KeyLoginReason::OldFormat)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;
    use crate::private_keys::tests::Folder;
    use crate::storage::tests::{draft, save, server, TempStore};
    use serde_json::json;

    /// Хранилище с сервером, на который входят по паролю, и папка ключей.
    struct Bench {
        temp: TempStore,
        folder: Folder,
        server: ServerProfile,
    }

    impl Bench {
        /// Хранилище паролей отперто.
        fn new() -> Self {
            let temp = TempStore::new();
            temp.store
                .unlock_credentials("master-password-for-tests")
                .unwrap();
            let server = save(&temp.store, &draft("web"));
            Self {
                temp,
                folder: Folder::new(),
                server,
            }
        }

        /// Сохраняет другой сервер с этим файлом ключа и фразой.
        fn neighbour(&self, path: &str, phrase: &str) {
            let fields = json!({
                "name": "other", "authMethod": "privateKey", "keyPath": path,
                "keyPassphrase": phrase,
            });
            save(&self.temp.store, &server(fields));
        }

        /// Путь файла этой папки.
        fn path(&self, name: &str) -> String {
            self.folder.0.join(name).to_string_lossy().into_owned()
        }

        /// Имена ключей и то, что о них сказано.
        fn listed(&self) -> Vec<(String, LoginKeyState)> {
            list(&self.temp.store, &self.server.id, &self.folder.0)
                .unwrap()
                .into_iter()
                .map(|key| (key.name, key.state))
                .collect()
        }

        /// Готовит вход ключом из файла.
        fn prepare(&self, name: &str, phrase: Option<&str>) -> Result<Login, AppError> {
            let phrase = phrase.map(|text| Secret::from(text.to_string()));
            let path = self.path(name);
            let choice = LoginKeyChoice::File { path, phrase };
            prepare(&self.temp.store, &self.server, &choice)
        }

        /// Причина, по которой вход не подготовлен.
        fn refusal(&self, name: &str, phrase: Option<&str>) -> KeyLoginReason {
            let error = self.prepare(name, phrase).unwrap_err();
            KeyLoginFailure::of(&error)
                .unwrap_or_else(|| panic!("{error}"))
                .reason
        }
    }

    /// Доводы программы для ключа RSA старого вида.
    const OLD: [&str; 6] = ["-t", "rsa", "-b", "2048", "-m", "PEM"];

    /// Каждый ключ показан, и у негодного названа причина.
    #[test]
    fn every_key_is_listed_with_its_state() {
        let bench = Bench::new();
        assert!(bench.listed().is_empty());
        bench.folder.keygen("plain", &["-t", "ed25519", "-N", ""]);
        bench
            .folder
            .keygen("locked", &["-t", "ed25519", "-N", "right words"]);
        bench
            .folder
            .keygen("old", &[&OLD[..], &["-N", ""]].concat());
        bench
            .folder
            .keygen("old-locked", &[&OLD[..], &["-N", "right words"]].concat());
        bench
            .folder
            .keygen("lone", &[&OLD[..], &["-N", ""]].concat());
        std::fs::remove_file(bench.path("lone.pub")).unwrap();
        let state = |locked| {
            [
                ("locked", locked),
                ("lone", LoginKeyState::NoPublicHalf),
                ("old", LoginKeyState::Ready),
                ("old-locked", LoginKeyState::OldFormat),
                ("plain", LoginKeyState::Ready),
            ]
            .map(|(name, state)| (name.to_string(), state))
        };
        assert_eq!(bench.listed(), state(LoginKeyState::NeedsPhrase));
        // Устаревшая фраза у другого сервера ничего не обещает.
        bench.neighbour(&bench.path("locked"), "former words");
        assert_eq!(bench.listed(), state(LoginKeyState::NeedsPhrase));
        bench.neighbour(&bench.path("locked"), "right words");
        assert_eq!(bench.listed(), state(LoginKeyState::PhraseSaved));
        bench.temp.store.credentials().lock();
        assert_eq!(bench.listed(), state(LoginKeyState::PhraseUnknown));

        assert_eq!(bench.refusal("lone", None), KeyLoginReason::NoPublicHalf);
        assert_eq!(
            bench.refusal("old-locked", Some("right words")),
            KeyLoginReason::OldFormat
        );
        assert_eq!(bench.refusal("absent", None), KeyLoginReason::NoKey);
        assert_eq!(bench.refusal("plain.pub", None), KeyLoginReason::NoKey);
    }

    /// Один файл узнаётся, записан ли путь целиком или через домашнюю папку.
    #[test]
    fn a_path_from_the_home_folder_is_the_same_file() {
        let path = dirs::home_dir().unwrap().join(".ssh/work");
        assert!(leads_to(Some("~/.ssh/work"), &path));
        assert!(leads_to(path.to_str(), &path));
        assert!(!leads_to(Some("~/.ssh/other"), &path));
        assert!(!leads_to(None, &path));
    }

    /// Папки с ключами может не быть вовсе, и это не ошибка.
    #[test]
    fn a_missing_folder_has_no_keys() {
        let bench = Bench::new();
        let absent = bench.folder.0.join("absent");
        assert!(list(&bench.temp.store, "", &absent).unwrap().is_empty());
    }

    /// Фраза сверяется с файлом до сервера, а сохранённая у другого сервера с тем
    /// же файлом берётся оттуда.
    #[test]
    fn the_phrase_is_checked_or_found() {
        let bench = Bench::new();
        bench
            .folder
            .keygen("key", &["-t", "ed25519", "-N", "right words"]);
        let phrase = |login: Login| login.phrase.map(|phrase| phrase.to_string());
        let right = Some("right words".to_string());
        assert_eq!(bench.refusal("key", None), KeyLoginReason::PhraseNeeded);
        assert_eq!(bench.refusal("key", Some("")), KeyLoginReason::PhraseNeeded);
        assert_eq!(
            bench.refusal("key", Some("wrong")),
            KeyLoginReason::PhraseWrong
        );
        assert_eq!(
            phrase(bench.prepare("key", Some("right words")).unwrap()),
            right
        );
        bench.neighbour(&bench.path("key"), "former words");
        bench.neighbour(&bench.path("key"), "right words");
        assert_eq!(phrase(bench.prepare("key", None).unwrap()), right);
        // Заперто: спросят мастер-пароль, а введённой фразе он не нужен.
        bench.temp.store.credentials().lock();
        assert_eq!(
            bench.prepare("key", None).unwrap_err(),
            AppError::VAULT_LOCKED
        );
        assert_eq!(
            phrase(bench.prepare("key", Some("right words")).unwrap()),
            right
        );
    }

    /// Меняется только способ входа, а на сервер пойдёт открытая половина.
    #[test]
    fn only_the_way_to_log_in_changes() {
        let bench = Bench::new();
        bench.folder.keygen("key", &["-t", "ed25519", "-N", ""]);
        let login = bench.prepare("key", None).unwrap();
        assert_eq!(login.profile.auth_method, AuthMethod::PrivateKey);
        assert_eq!(login.profile.key_path, Some(bench.path("key")));
        assert_eq!(login.profile.name, bench.server.name);
        assert!(login.phrase.is_none());
        let public = std::fs::read_to_string(bench.path("key.pub")).unwrap();
        assert_eq!(login.line, public.trim_end());

        let choice = LoginKeyChoice::Agent {
            public_key: login.line.clone(),
        };
        let agent = prepare(&bench.temp.store, &bench.server, &choice).unwrap();
        assert_eq!(agent.profile.auth_method, AuthMethod::Agent);
        assert_eq!(agent.profile.agent_key, Some(login.line));
        assert_eq!(agent.profile.key_path, None);
        let choice = LoginKeyChoice::Agent {
            public_key: "not a key".to_string(),
        };
        assert!(prepare(&bench.temp.store, &bench.server, &choice).is_err());
    }

    /// Пустая фраза — не согласие на ключ без фразы, а сбой записи назван.
    #[test]
    fn a_key_without_a_phrase_is_a_choice() {
        let bench = Bench::new();
        let reason = |result: Result<LoginKeyFile, AppError>| {
            KeyLoginFailure::of(&result.unwrap_err()).unwrap().reason
        };
        let empty = Secret::default();
        assert_eq!(
            reason(create(&bench.folder.0, Some(&empty))),
            KeyLoginReason::PhraseNeeded
        );
        bench.folder.write("file", b"");
        assert_eq!(
            reason(create(&bench.folder.0.join("file/.ssh"), None)),
            KeyLoginReason::NotCreated
        );
        let made = create(&bench.folder.0, None).unwrap();
        assert_eq!(made.state, LoginKeyState::Ready);
        assert_eq!(bench.listed(), [(made.name, LoginKeyState::Ready)]);
    }
}
