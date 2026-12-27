//! Хранилище секретов серверов: один файл, зашифрованный ключом из
//! мастер-пароля.
//!
//! Заперто оно или нет, на открытые соединения не влияет: секрет нужен только в
//! момент входа. Файл всегда заменяется новым целиком, а содержимое в памяти
//! меняется после того, как файл записан, поэтому сбой оставляет прежнее.
//!
//! Если приложением долго не пользуются, хранилище запирается само. Срок
//! сверяется при каждом обращении, а не только по расписанию: после сна
//! компьютера просроченный секрет не достанется никому.

use crate::credential_failure::{CredentialFailure, CredentialReason};
use crate::models::{CredentialStatus, SavedSecrets, SecretChange, SecretChanges};
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};
use uuid::Uuid;
use zeroize::{Zeroize as _, Zeroizing};

/// Отметка формата, а не приложения: в ней имя Serverbox, на котором основан этот
/// проект, чтобы его хранилища оставались читаемыми.
const FILE_MAGIC: &[u8] = b"SERVERBOX-CREDENTIALS";
const FILE_VERSION: u8 = 1;
const SALT_LENGTH: usize = 16;
const NONCE_LENGTH: usize = 12;
const KEY_LENGTH: usize = 32;
/// Сколько знаков в мастер-пароле не меньше.
const MIN_MASTER_PASSWORD_LENGTH: usize = 8;
/// Как часто сверять срок простоя, если к хранилищу никто не обращается.
const IDLE_CHECK_INTERVAL: Duration = Duration::from_secs(10);

/// Соль, из которой вместе с мастер-паролем получается ключ.
type Salt = [u8; SALT_LENGTH];
/// Ключ шифрования; стирается из памяти вместе с последним владельцем.
type Key = Zeroizing<[u8; KEY_LENGTH]>;

/// Секрет сервера.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SecretKind {
    Password,
    KeyPassphrase,
    SudoPassword,
}

/// Секрет открытым текстом; стирается из памяти, когда больше не нужен.
#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Secret(String);

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl std::ops::Deref for Secret {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    /// Сам секрет в отладочный вывод не попадает.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(..)")
    }
}

/// Секреты одного сервера.
#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
struct ServerCredentials {
    password: Option<Secret>,
    key_passphrase: Option<Secret>,
    sudo_password: Option<Secret>,
}

/// Содержимое файла после расшифровки.
#[derive(Clone, Default, Deserialize, Serialize)]
struct CredentialDocument {
    #[serde(default)]
    servers: HashMap<String, ServerCredentials>,
}

/// Открытое хранилище.
struct Unlocked {
    key: Key,
    salt: Salt,
    document: CredentialDocument,
}

/// Когда запереть хранилище, которым не пользуются.
struct IdleLock {
    /// Срок простоя; `None` — не запирать.
    limit: Option<Duration>,
    /// Когда приложением пользовались. Часы настенные: время сна компьютера
    /// входит в простой.
    last_used: SystemTime,
    /// Идёт ли работа, начатая не позже этого времени. Ей секрет может
    /// понадобиться ещё раз, поэтому запирание её дожидается.
    working_since: fn(SystemTime) -> bool,
}

/// Файл и то, что из него сейчас в памяти.
struct CredentialState {
    path: PathBuf,
    /// `None`, пока хранилище заперто.
    unlocked: Option<Unlocked>,
    idle: IdleLock,
}

/// Секреты сервера до изменения: ими отменяют запись, если сервер сохранить не
/// удалось.
pub(crate) struct Undo {
    server_id: String,
    previous: Option<ServerCredentials>,
}

/// Хранилище секретов; копии ведут к одному и тому же.
#[derive(Clone)]
pub struct CredentialStore {
    inner: Arc<Mutex<CredentialState>>,
}

impl ServerCredentials {
    /// Место секрета такого вида.
    fn slot(&mut self, kind: SecretKind) -> &mut Option<Secret> {
        match kind {
            SecretKind::Password => &mut self.password,
            SecretKind::KeyPassphrase => &mut self.key_passphrase,
            SecretKind::SudoPassword => &mut self.sudo_password,
        }
    }

    /// Секрет такого вида; пустая строка секретом не считается: её могла
    /// записать прежняя версия.
    fn get(&self, kind: SecretKind) -> Option<&Secret> {
        match kind {
            SecretKind::Password => self.password.as_ref(),
            SecretKind::KeyPassphrase => self.key_passphrase.as_ref(),
            SecretKind::SudoPassword => self.sudo_password.as_ref(),
        }
        .filter(|secret| !secret.is_empty())
    }

    /// Применяет выбор из формы.
    fn apply(&mut self, changes: &SecretChanges) {
        for (kind, change) in changes.each() {
            match change {
                SecretChange::Keep => {}
                SecretChange::Set(secret) if !secret.is_empty() => {
                    *self.slot(kind) = Some(secret.clone());
                }
                SecretChange::Set(_) | SecretChange::Clear => *self.slot(kind) = None,
            }
        }
    }
}

impl CredentialDocument {
    /// Записывает секреты сервера; сервер без секретов в файле не остаётся.
    fn put(&mut self, server_id: &str, credentials: Option<ServerCredentials>) {
        match credentials.filter(|value| *value != ServerCredentials::default()) {
            Some(value) => self.servers.insert(server_id.to_string(), value),
            None => self.servers.remove(server_id),
        };
    }
}

impl CredentialState {
    /// Когда хранилище пора запереть; `None` — никогда.
    fn deadline(&self) -> Option<SystemTime> {
        let idle = &self.idle;
        idle.limit
            .and_then(|limit| idle.last_used.checked_add(limit))
    }

    /// Запирает хранилище, если срок простоя вышел. Часы, переведённые назад,
    /// начинают срок заново: иначе он стал бы длиннее на величину перевода.
    fn expire(&mut self, now: SystemTime) {
        if now < self.idle.last_used {
            self.idle.last_used = now;
        }
        let deadline = self.deadline();
        if self.unlocked.is_some()
            && deadline
                .is_some_and(|deadline| now >= deadline && !(self.idle.working_since)(deadline))
        {
            self.unlocked = None;
        }
    }

    /// Ошибка, с которой ворота вопросов попросят мастер-пароль или предложат
    /// придумать его.
    fn locked(&self) -> String {
        if self.path.exists() {
            "MASTER_PASSWORD_REQUIRED: Unlock the credential vault to continue.".to_string()
        } else {
            "MASTER_PASSWORD_SETUP_REQUIRED: Create a master password to protect saved credentials."
                .to_string()
        }
    }

    /// Записывает изменённое содержимое; в памяти оно меняется только вместе с
    /// файлом.
    fn change(&mut self, change: impl FnOnce(&mut CredentialDocument)) -> Result<(), String> {
        let Some(unlocked) = self.unlocked.as_mut() else {
            return Err(self.locked());
        };
        let mut document = unlocked.document.clone();
        change(&mut document);
        write_file(&self.path, &unlocked.key, &unlocked.salt, &document)?;
        unlocked.document = document;
        Ok(())
    }

    /// Что видно о хранилище снаружи.
    fn status(&self) -> CredentialStatus {
        CredentialStatus {
            configured: self.path.exists(),
            unlocked: self.unlocked.is_some(),
        }
    }
}

impl CredentialStore {
    /// Хранилище по этому пути. Файла может ещё не быть, и он не читается.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Could not create credential vault directory: {error}"))?;
        }
        Ok(Self {
            inner: Arc::new(Mutex::new(CredentialState {
                path: path.to_path_buf(),
                unlocked: None,
                idle: IdleLock {
                    limit: None,
                    last_used: SystemTime::now(),
                    working_since: |_| false,
                },
            })),
        })
    }

    /// Начинает следить за простоем; вызывается один раз при запуске.
    /// `working_since` отвечает, идёт ли работа, начатая не позже этого времени.
    pub(crate) fn watch_idle(
        &self,
        limit: Option<Duration>,
        working_since: fn(SystemTime) -> bool,
    ) {
        {
            let mut state = self.state();
            state.idle.limit = limit;
            state.idle.working_since = working_since;
        }
        let store = self.clone();
        thread::spawn(move || loop {
            thread::sleep(IDLE_CHECK_INTERVAL);
            drop(store.state());
        });
    }

    /// Меняет срок простоя; `None` — не запирать.
    pub(crate) fn set_idle_limit(&self, limit: Option<Duration>) {
        self.state().idle.limit = limit;
    }

    /// Приложением пользуются: срок начинается заново. Уже вышедший срок это не
    /// отменяет, даже если запирание пока держит идущая работа: за компьютер мог
    /// сесть кто-то другой.
    pub(crate) fn note_use(&self) {
        let mut state = self.state();
        let now = SystemTime::now();
        if state.deadline().is_none_or(|deadline| now < deadline) {
            state.idle.last_used = now;
        }
    }

    /// Состояние под замком, со сверенным сроком простоя. Паника под замком
    /// ничего не портит: содержимое меняется одним присваиванием.
    fn state(&self) -> MutexGuard<'_, CredentialState> {
        let mut state = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        state.expire(SystemTime::now());
        state
    }

    /// Есть ли файл и открыт ли он.
    pub fn status(&self) -> CredentialStatus {
        self.state().status()
    }

    /// Открывает хранилище, а если его ещё нет, назначает мастер-пароль будущему:
    /// файл появится с первым секретом.
    pub fn unlock(&self, password: &str) -> Result<CredentialStatus, String> {
        let mut state = self.state();
        state.unlocked = Some(if state.path.exists() {
            read_file(&state.path, password)?
        } else {
            check_new_password(password)?;
            let salt = new_salt();
            Unlocked {
                key: derive_key(password, &salt)?,
                salt,
                document: CredentialDocument::default(),
            }
        });
        state.idle.last_used = SystemTime::now();
        Ok(state.status())
    }

    /// Стирает ключ и секреты из памяти. Открытые соединения живут дальше.
    pub(crate) fn lock(&self) -> CredentialStatus {
        let mut state = self.state();
        state.unlocked = None;
        state.status()
    }

    /// Стирает секреты серверов, которых больше нет: их удалили, пока хранилище
    /// было заперто. Неудача не мешает работе, следующее отпирание повторит.
    pub(crate) fn forget_unknown(&self, known: &HashSet<String>) {
        let mut state = self.state();
        let stale = state
            .unlocked
            .as_ref()
            .is_some_and(|open| open.document.servers.keys().any(|id| !known.contains(id)));
        if stale {
            if let Err(error) =
                state.change(|document| document.servers.retain(|id, _| known.contains(id)))
            {
                eprintln!("Could not erase the secrets of deleted servers: {error}");
            }
        }
    }

    /// Секрет сервера; `None`, если он не сохранён.
    pub(crate) fn get(
        &self,
        server_id: &str,
        kind: SecretKind,
    ) -> Result<Option<Zeroizing<String>>, String> {
        let state = self.state();
        let Some(unlocked) = &state.unlocked else {
            return if state.path.exists() {
                Err(state.locked())
            } else {
                Ok(None)
            };
        };
        Ok(unlocked
            .document
            .servers
            .get(server_id)
            .and_then(|credentials| credentials.get(kind))
            .map(|secret| Zeroizing::new(secret.to_string())))
    }

    /// Какие секреты сервера сохранены; `None`, если хранилище заперто и узнать
    /// это нельзя.
    pub(crate) fn saved(&self, server_id: &str) -> Option<SavedSecrets> {
        let state = self.state();
        let nothing = CredentialDocument::default();
        let document = match &state.unlocked {
            Some(unlocked) => &unlocked.document,
            None if state.path.exists() => return None,
            None => &nothing,
        };
        let credentials = document.servers.get(server_id);
        let has = |kind| credentials.is_some_and(|value| value.get(kind).is_some());
        Some(SavedSecrets {
            password: has(SecretKind::Password),
            key_passphrase: has(SecretKind::KeyPassphrase),
            sudo_password: has(SecretKind::SudoPassword),
        })
    }

    /// Записывает секреты сервера по выбору из формы. Оставленные берутся у
    /// `source`: у самого сервера или у того, с которого снимают копию. Ответ
    /// возвращает прежнее, если сервер сохранить не удастся; `None`, если
    /// менять было нечего и мастер-пароль не нужен.
    pub(crate) fn change(
        &self,
        server_id: &str,
        source: &str,
        changes: &SecretChanges,
    ) -> Result<Option<Undo>, String> {
        let mut state = self.state();
        let sets = changes
            .each()
            .iter()
            .any(|(_, change)| matches!(change, SecretChange::Set(secret) if !secret.is_empty()));
        // Своё, которое велено оставить, и так на месте.
        let untouched = source == server_id
            && changes
                .each()
                .iter()
                .all(|(_, change)| matches!(change, SecretChange::Keep));
        let empty = state.unlocked.is_none() && !state.path.exists();
        if untouched || (empty && !sets) {
            return Ok(None);
        }
        let Some(unlocked) = &state.unlocked else {
            return Err(state.locked());
        };
        let servers = &unlocked.document.servers;
        let previous = servers.get(server_id).cloned();
        let mut next = servers.get(source).cloned().unwrap_or_default();
        next.apply(changes);
        if next == previous.clone().unwrap_or_default() {
            return Ok(None);
        }
        state.change(|document| document.put(server_id, Some(next)))?;
        Ok(Some(Undo {
            server_id: server_id.to_string(),
            previous,
        }))
    }

    /// Возвращает секреты, какими они были до [`Self::change`].
    pub(crate) fn undo(&self, undo: Undo) -> Result<(), String> {
        self.state()
            .change(|document| document.put(&undo.server_id, undo.previous))
    }

    /// Стирает секреты сервера. `false` — они ещё в файле: хранилище заперто или
    /// файл не записан, и сотрёт их следующее отпирание.
    pub(crate) fn remove(&self, server_id: &str) -> bool {
        let mut state = self.state();
        match &state.unlocked {
            Some(unlocked) if !unlocked.document.servers.contains_key(server_id) => true,
            Some(_) => state
                .change(|document| document.put(server_id, None))
                .is_ok(),
            None => !state.path.exists(),
        }
    }

    /// Перешифровывает хранилище новым мастер-паролем. При отказе остаются и
    /// прежний файл, и прежний пароль.
    pub(crate) fn change_master_password(
        &self,
        current: &str,
        new: &str,
    ) -> Result<CredentialStatus, String> {
        check_new_password(new)?;
        let mut state = self.state();
        if !state.path.exists() {
            return Err(CredentialFailure::new(CredentialReason::NotConfigured, "").into_error());
        }
        let Unlocked { document, .. } = read_file(&state.path, current)?;
        let salt = new_salt();
        let key = derive_key(new, &salt)?;
        write_file(&state.path, &key, &salt, &document)?;
        state.unlocked = Some(Unlocked {
            key,
            salt,
            document,
        });
        state.idle.last_used = SystemTime::now();
        Ok(state.status())
    }

    /// Удаляет хранилище со всеми секретами. Мастер-пароль не нужен: файл и так
    /// может удалить любой, кто сидит за этим компьютером, а забывший пароль
    /// остался бы без выхода.
    pub(crate) fn reset(&self) -> Result<CredentialStatus, String> {
        let mut state = self.state();
        match fs::remove_file(&state.path) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(CredentialFailure::new(CredentialReason::NotDeleted, error).into_error())
            }
            _ => {
                state.unlocked = None;
                Ok(state.status())
            }
        }
    }
}

/// Годится ли новый мастер-пароль.
fn check_new_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_MASTER_PASSWORD_LENGTH {
        return Err(CredentialFailure::new(CredentialReason::TooShort, "").into_error());
    }
    Ok(())
}

/// Случайная соль для нового мастер-пароля.
fn new_salt() -> Salt {
    let mut salt = [0; SALT_LENGTH];
    OsRng.fill_bytes(&mut salt);
    salt
}

/// Ключ шифрования из мастер-пароля. Работает долго нарочно: подбор обходится
/// дорого.
fn derive_key(password: &str, salt: &Salt) -> Result<Key, String> {
    let mut key = Zeroizing::new([0; KEY_LENGTH]);
    Params::new(64 * 1024, 3, 1, Some(KEY_LENGTH))
        .and_then(|params| {
            Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(
                password.as_bytes(),
                salt,
                &mut *key,
            )
        })
        .map_err(|error| format!("Could not derive the credential encryption key: {error}"))?;
    Ok(key)
}

/// Читает и расшифровывает файл. Неверный пароль и испорченный файл шифр не
/// различает.
fn read_file(path: &Path, password: &str) -> Result<Unlocked, String> {
    let bytes = fs::read(path)
        .map_err(|error| CredentialFailure::new(CredentialReason::NotRead, error).into_error())?;
    let unsupported = || CredentialFailure::new(CredentialReason::Unsupported, "").into_error();
    let (salt, nonce, ciphertext) = parse_file(&bytes).ok_or_else(unsupported)?;
    let key = derive_key(password, &salt)?;
    let plaintext = Zeroizing::new(
        Aes256Gcm::new_from_slice(&*key)
            .map_err(|_| "Could not initialize credential encryption".to_string())?
            .decrypt(Nonce::from_slice(&nonce), ciphertext)
            .map_err(|_| {
                "MASTER_PASSWORD_INVALID: The master password is incorrect or the vault is damaged."
                    .to_string()
            })?,
    );
    Ok(Unlocked {
        key,
        salt,
        // Содержимое подлинное, раз расшифровалось, но приложение его не знает.
        document: serde_json::from_slice(&plaintext).map_err(|_| unsupported())?,
    })
}

/// Части файла хранилища: соль, nonce и зашифрованное содержимое.
type VaultParts<'a> = (Salt, [u8; NONCE_LENGTH], &'a [u8]);

/// Разбирает файл хранилища на части, не расшифровывая его. `None`, если файл
/// короче заголовка, начинается не с отметки формата или записан новой версией.
fn parse_file(bytes: &[u8]) -> Option<VaultParts<'_>> {
    let rest = bytes
        .strip_prefix(FILE_MAGIC)?
        .strip_prefix(&[FILE_VERSION])?;
    let (salt, rest) = rest.split_first_chunk()?;
    let (nonce, ciphertext) = rest.split_first_chunk()?;
    (!ciphertext.is_empty()).then_some((*salt, *nonce, ciphertext))
}

/// Шифрует содержимое и заменяет им файл.
fn write_file(
    path: &Path,
    key: &Key,
    salt: &Salt,
    document: &CredentialDocument,
) -> Result<(), String> {
    let failure =
        |error: String| CredentialFailure::new(CredentialReason::NotWritten, error).into_error();
    let plaintext =
        Zeroizing::new(serde_json::to_vec(document).map_err(|error| failure(error.to_string()))?);
    let mut nonce = [0; NONCE_LENGTH];
    OsRng.fill_bytes(&mut nonce);
    let ciphertext = Aes256Gcm::new_from_slice(&**key)
        .map_err(|error| failure(error.to_string()))?
        .encrypt(Nonce::from_slice(&nonce), plaintext.as_ref())
        .map_err(|error| failure(error.to_string()))?;
    let bytes = [
        FILE_MAGIC,
        &[FILE_VERSION],
        salt.as_slice(),
        &nonce,
        &ciphertext,
    ]
    .concat();
    replace_file(path, &bytes).map_err(|error| failure(error.to_string()))
}

/// Заменяет файл целиком: новый пишется рядом и встаёт на место переименованием.
/// До этого прежний не трогают, поэтому сбой в любой момент оставляет один из двух.
fn replace_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = path.with_file_name(format!(".{name}.{}.tmp", Uuid::new_v4()));
    let written = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if written.is_err() {
        // Недописанный файл никому не нужен, а важна здесь первая ошибка.
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    /// Хранилище прежней версии с паролем `correct horse`: у `one` пароль `login`
    /// и пароль sudo `root`, у `two` фраза ключа `phrase`.
    const OLD_VAULT: &str = "U0VSVkVSQk9YLUNSRURFTlRJQUxTAefIJuIjfbwgfKwhKNn0T/+kGywCkoRgzGBRKtfVagEDl+LsW0uY0Sj6tyqRQaiKNbn6MpXImNPgZj3viCBfPhND/S0/YxJ7yHv0vvb9AZTfm61IZqmZNvl1RbtLSuaBGjOdKfMu3hWMiaMRxR9R0L5nqVmimmmTsICM5xtCTNR/74yVnkbVWWZ029o+cEMZO0/4i7n2LYzabKY4nIX8iRTQYAfzAR8wdaDtp/suGSS0hI/hbQWBawOqWOsqu6WFQMkyUwVROG/m";

    /// Временная папка с хранилищем прежней версии.
    struct Vault {
        folder: PathBuf,
        store: CredentialStore,
    }

    impl Vault {
        /// Создаёт папку без хранилища.
        fn empty() -> Self {
            let folder = std::env::temp_dir().join(format!("sbx-vault-{}", Uuid::new_v4()));
            let store = CredentialStore::open(&folder.join("vault")).unwrap();
            Self { folder, store }
        }

        /// Кладёт в папку хранилище прежней версии; оно заперто.
        fn old() -> Self {
            let vault = Self::empty();
            fs::write(vault.path(), STANDARD.decode(OLD_VAULT).unwrap()).unwrap();
            vault
        }

        /// Файл хранилища.
        fn path(&self) -> PathBuf {
            self.folder.join("vault")
        }

        /// Секрет открытым текстом.
        fn secret(&self, server: &str, kind: SecretKind) -> Option<String> {
            let secret = self.store.get(server, kind).unwrap();
            secret.map(|secret| secret.to_string())
        }

        /// Запрещает или снова разрешает создавать файлы в папке.
        #[cfg(unix)]
        fn writable(&self, yes: bool) {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = if yes { 0o700 } else { 0o500 };
            fs::set_permissions(&self.folder, fs::Permissions::from_mode(mode)).unwrap();
        }
    }

    impl Drop for Vault {
        fn drop(&mut self) {
            #[cfg(unix)]
            self.writable(true);
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    /// Выбор «записать» для одного секрета.
    fn set(value: &str) -> SecretChange {
        SecretChange::Set(Secret(value.to_string()))
    }

    /// Причина отказа; у просьбы о мастер-пароле её нет.
    fn reason(error: String) -> Option<CredentialReason> {
        CredentialFailure::parse(&error).map(|failure| failure.reason)
    }

    /// Файл прежней версии открывается тем же паролем, а чужой пароль и чужой
    /// файл названы по-разному.
    #[test]
    fn a_vault_of_the_previous_version_is_read() {
        let vault = Vault::old();
        assert!(vault.store.saved("one").is_none());
        let error = vault.store.unlock("wrong horse").unwrap_err();
        assert!(error.starts_with("MASTER_PASSWORD_INVALID:"));
        assert!(!vault.store.status().unlocked);
        vault.store.unlock("correct horse").unwrap();
        assert_eq!(
            vault.secret("one", SecretKind::Password).as_deref(),
            Some("login")
        );
        assert_eq!(
            vault.secret("two", SecretKind::KeyPassphrase).as_deref(),
            Some("phrase")
        );
        let saved = vault.store.saved("one").unwrap();
        assert!(saved.password && saved.sudo_password && !saved.key_passphrase);
        fs::write(vault.path(), b"something else").unwrap();
        let error = vault.store.unlock("correct horse").unwrap_err();
        assert_eq!(reason(error), Some(CredentialReason::Unsupported));
    }

    /// Без секретов мастер-пароль не спрашивают, а с первым просят придумать.
    #[test]
    fn the_master_password_is_asked_only_for_a_secret() {
        let vault = Vault::empty();
        let mut changes = SecretChanges::default();
        assert!(vault
            .store
            .change("new", "new", &changes)
            .unwrap()
            .is_none());
        changes.password = SecretChange::Clear;
        assert!(vault
            .store
            .change("new", "new", &changes)
            .unwrap()
            .is_none());
        assert!(vault.store.remove("new"));
        assert!(!vault.store.saved("new").unwrap().password);
        changes.password = set("login");
        let error = vault.store.change("new", "new", &changes).err().unwrap();
        assert!(error.starts_with("MASTER_PASSWORD_SETUP_REQUIRED:"));
        assert_eq!(
            reason(vault.store.unlock("short").unwrap_err()),
            Some(CredentialReason::TooShort)
        );
        vault.store.unlock("long enough").unwrap();
        vault.store.change("new", "new", &changes).unwrap();
        vault.store.lock();
        let kept = SecretChanges::default();
        assert!(vault.store.change("new", "new", &kept).unwrap().is_none());
        assert!(vault.store.get("new", SecretKind::Password).is_err());
    }

    /// Каждый секрет меняется отдельно, копия берёт оставленное у источника, а
    /// отмена возвращает прежнее.
    #[test]
    fn secrets_are_changed_one_by_one() {
        let vault = Vault::old();
        vault.store.unlock("correct horse").unwrap();
        let changes = SecretChanges {
            sudo_password: SecretChange::Clear,
            ..SecretChanges::default()
        };
        let undo = vault.store.change("one", "one", &changes).unwrap().unwrap();
        assert_eq!(vault.secret("one", SecretKind::SudoPassword), None);
        assert_eq!(
            vault.secret("one", SecretKind::Password).as_deref(),
            Some("login")
        );
        vault.store.undo(undo).unwrap();
        assert_eq!(
            vault.secret("one", SecretKind::SudoPassword).as_deref(),
            Some("root")
        );
        let changes = SecretChanges {
            password: set("other"),
            ..SecretChanges::default()
        };
        let undo = vault
            .store
            .change("copy", "one", &changes)
            .unwrap()
            .unwrap();
        assert_eq!(
            vault.secret("copy", SecretKind::Password).as_deref(),
            Some("other")
        );
        assert_eq!(
            vault.secret("copy", SecretKind::SudoPassword).as_deref(),
            Some("root")
        );
        vault.store.undo(undo).unwrap();
        assert_eq!(vault.secret("copy", SecretKind::Password), None);
    }

    /// Секреты сервера, удалённого при запертом хранилище, стирает отпирание.
    #[test]
    fn secrets_of_deleted_servers_go_with_the_next_unlock() {
        let vault = Vault::old();
        assert!(!vault.store.remove("one"));
        vault.store.unlock("correct horse").unwrap();
        vault
            .store
            .forget_unknown(&HashSet::from(["two".to_string()]));
        vault.store.lock();
        vault.store.unlock("correct horse").unwrap();
        assert_eq!(vault.secret("one", SecretKind::Password), None);
        assert_eq!(
            vault.secret("two", SecretKind::KeyPassphrase).as_deref(),
            Some("phrase")
        );
        assert!(vault.store.remove("two"));
    }

    /// Смена требует нынешний пароль и сохраняет секреты, сброс пароля не
    /// требует.
    #[test]
    fn the_master_password_is_changed_and_reset() {
        let vault = Vault::old();
        let change = |current, new| vault.store.change_master_password(current, new);
        assert!(change("wrong horse", "new password")
            .unwrap_err()
            .starts_with("MASTER_PASSWORD_INVALID:"));
        assert_eq!(
            reason(change("correct horse", "short").unwrap_err()),
            Some(CredentialReason::TooShort)
        );
        change("correct horse", "new password").unwrap();
        vault.store.lock();
        assert!(vault.store.unlock("correct horse").is_err());
        vault.store.unlock("new password").unwrap();
        assert_eq!(
            vault.secret("one", SecretKind::Password).as_deref(),
            Some("login")
        );
        vault.store.lock();
        let status = vault.store.reset().unwrap();
        assert!(!status.configured && !status.unlocked);
        assert!(!vault.path().exists());
        assert_eq!(
            reason(change("new password", "other password").unwrap_err()),
            Some(CredentialReason::NotConfigured)
        );
        vault.store.reset().unwrap();
    }

    /// Незаписанный файл оставляет прежнее и в памяти, и на диске, и мусора после
    /// него нет.
    #[cfg(unix)]
    #[test]
    fn a_failed_write_keeps_everything() {
        let vault = Vault::old();
        vault.store.unlock("correct horse").unwrap();
        vault.writable(false);
        if fs::write(vault.folder.join("probe"), b"").is_ok() {
            eprintln!("SKIPPED: root ignores the permissions of a folder");
            return;
        }
        let changes = SecretChanges {
            password: set("other"),
            ..SecretChanges::default()
        };
        let error = vault.store.change("one", "one", &changes).err().unwrap();
        assert_eq!(reason(error), Some(CredentialReason::NotWritten));
        let error = vault
            .store
            .change_master_password("correct horse", "new password")
            .unwrap_err();
        assert_eq!(reason(error), Some(CredentialReason::NotWritten));
        assert_eq!(
            reason(vault.store.reset().unwrap_err()),
            Some(CredentialReason::NotDeleted)
        );
        assert_eq!(
            vault.secret("one", SecretKind::Password).as_deref(),
            Some("login")
        );
        vault.writable(true);
        assert_eq!(fs::read_dir(&vault.folder).unwrap().count(), 1);
        vault.store.unlock("correct horse").unwrap();
        assert_eq!(
            vault.secret("one", SecretKind::Password).as_deref(),
            Some("login")
        );
    }

    /// В отладочный вывод секрет не попадает.
    #[test]
    fn a_secret_is_not_printed() {
        assert!(!format!("{:?}", set("login")).contains("login"));
    }

    /// Открытое хранилище со сроком в полчаса, которым пользовались в `used`.
    fn idle_since(used: SystemTime, working_since: fn(SystemTime) -> bool) -> Vault {
        let vault = Vault::old();
        vault.store.unlock("correct horse").unwrap();
        let mut state = vault.store.inner.lock().unwrap();
        state.idle = IdleLock {
            limit: Some(HALF_AN_HOUR),
            last_used: used,
            working_since,
        };
        drop(state);
        vault
    }

    /// Обычный срок простоя.
    const HALF_AN_HOUR: Duration = Duration::from_secs(1800);

    /// Срок отсчитывается от последнего использования, а отключённый не выходит.
    #[test]
    fn an_unused_vault_locks_itself() {
        let start = SystemTime::now();
        let vault = idle_since(start, |_| false);
        let mut state = vault.store.inner.lock().unwrap();
        state.expire(start + HALF_AN_HOUR - Duration::from_secs(1));
        assert!(state.unlocked.is_some());
        state.idle.limit = None;
        state.expire(start + HALF_AN_HOUR * 100);
        assert!(state.unlocked.is_some());
        state.idle.limit = Some(HALF_AN_HOUR);
        state.expire(start + HALF_AN_HOUR);
        assert!(state.unlocked.is_none());
    }

    /// После сна просроченный секрет не выдаётся, даже если первым пришло
    /// нажатие клавиши; новый пароль начинает срок заново.
    #[test]
    fn an_outdated_secret_goes_to_nobody() {
        let long_ago = SystemTime::now() - HALF_AN_HOUR * 2;
        let vault = idle_since(long_ago, |_| false);
        vault.store.note_use();
        assert!(vault.store.get("one", SecretKind::Password).is_err());
        vault.store.unlock("correct horse").unwrap();
        assert!(vault.store.get("one", SecretKind::Password).is_ok());
        assert!(vault.store.status().unlocked);
    }

    /// Идущая операция получает секреты до конца, а потом хранилище запирается,
    /// даже если за это время к приложению подошли.
    #[test]
    fn running_work_holds_the_locking_back() {
        let long_ago = SystemTime::now() - HALF_AN_HOUR * 2;
        let vault = idle_since(long_ago, |moment| moment < SystemTime::now());
        assert!(vault.store.get("one", SecretKind::Password).is_ok());
        vault.store.note_use();
        vault.store.inner.lock().unwrap().idle.working_since = |_| false;
        assert!(!vault.store.status().unlocked);
    }

    /// Часы перевели назад: срок не становится длиннее.
    #[test]
    fn a_clock_set_back_starts_the_delay_again() {
        let start = SystemTime::now();
        let vault = idle_since(start + HALF_AN_HOUR * 48, |_| false);
        let mut state = vault.store.inner.lock().unwrap();
        state.expire(start);
        assert!(state.unlocked.is_some());
        state.expire(start + HALF_AN_HOUR);
        assert!(state.unlocked.is_none());
    }
}
