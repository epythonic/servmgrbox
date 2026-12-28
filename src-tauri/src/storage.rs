//! База приложения и хранилище паролей рядом с ней.

use crate::credentials::CredentialStatus;
use crate::credentials::{CredentialStore, SecretKind};
use crate::migrations::{self, UpgradeError};
use crate::models::{AuthMethod, ServerCard, ServerProfile};
use crate::AppError;
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, Params, Row};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use zeroize::Zeroizing;

/// Почему приложение не смогло открыть свои данные при запуске.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum StartupError {
    /// Базу обновила более новая версия приложения.
    DatabaseTooNew { path: String },
    /// База не открывается, повреждена или не обновилась.
    DatabaseUnreadable { path: String, detail: String },
    /// Хранилище паролей не открывается.
    CredentialsUnreadable { path: String, detail: String },
    /// Не удалось создать папку с данными.
    DataFolder { path: String, detail: String },
}

/// База приложения вместе с хранилищем паролей; копии ведут к одному и тому же.
#[derive(Clone)]
pub struct Store {
    connection: Arc<Mutex<Connection>>,
    credentials: CredentialStore,
    /// Файл с ключами серверов; `None`, если домашний каталог не найден.
    known_hosts: Option<PathBuf>,
}

impl Store {
    /// Файл с ключами серверов, общий с OpenSSH.
    pub(crate) fn known_hosts_path(&self) -> Result<&Path, AppError> {
        self.known_hosts
            .as_deref()
            .ok_or_else(|| "Could not locate your home directory for SSH host verification".into())
    }

    /// То же хранилище с другим файлом ключей: тесты не должны трогать
    /// настоящий `~/.ssh/known_hosts`.
    #[cfg(test)]
    pub(crate) fn with_known_hosts(mut self, path: PathBuf) -> Self {
        self.known_hosts = Some(path);
        self
    }

    /// Открывает базу и хранилище паролей, при необходимости обновляя схему.
    /// При ошибке файлы остаются такими, какими были.
    pub fn open(path: &Path, credentials_path: &Path) -> Result<Self, StartupError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| StartupError::DataFolder {
                path: parent.display().to_string(),
                detail: error.to_string(),
            })?;
        }
        let unreadable = |error: rusqlite::Error| StartupError::DatabaseUnreadable {
            path: path.display().to_string(),
            detail: error.to_string(),
        };
        let mut connection = Connection::open(path).map_err(unreadable)?;
        // Внутри транзакции эта настройка не действует, поэтому она стоит до обновления.
        connection
            .pragma_update(None, "foreign_keys", true)
            .map_err(unreadable)?;
        migrations::upgrade(&mut connection).map_err(|error| match error {
            UpgradeError::TooNew { found, supported } => {
                eprintln!("Database schema {found} is newer than the supported {supported}");
                StartupError::DatabaseTooNew {
                    path: path.display().to_string(),
                }
            }
            UpgradeError::Database(error) => unreadable(error),
        })?;
        let credentials = CredentialStore::open(credentials_path).map_err(|detail| {
            StartupError::CredentialsUnreadable {
                path: credentials_path.display().to_string(),
                detail: detail.to_string(),
            }
        })?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            credentials,
            known_hosts: dirs::home_dir().map(|home| home.join(".ssh").join("known_hosts")),
        })
    }

    /// Соединение с базой для модулей, у которых есть свои таблицы. Пока оно
    /// занято, остальные обращения к базе ждут: держать его во время работы с
    /// сервером нельзя.
    pub(crate) fn connection(&self) -> Result<MutexGuard<'_, Connection>, AppError> {
        Ok(self
            .connection
            .lock()
            // Незаконченную транзакцию паника откатила: база цела.
            .unwrap_or_else(PoisonError::into_inner))
    }

    /// Хранилище секретов. Соединение с базой берут раньше него, а не позже:
    /// иначе две операции ждали бы друг друга.
    pub(crate) fn credentials(&self) -> &CredentialStore {
        &self.credentials
    }

    /// Открывает хранилище паролей и стирает секреты серверов, удалённых, пока оно
    /// было заперто.
    pub(crate) fn unlock_credentials(&self, password: &str) -> Result<CredentialStatus, AppError> {
        let status = self.credentials.unlock(password)?;
        // База занята до конца сверки: сервер, который сейчас сохраняют, иначе
        // показался бы удалённым.
        let connection = self.connection()?;
        match server_list(&connection) {
            Ok(servers) => self
                .credentials
                .forget_unknown(&servers.into_iter().map(|server| server.id).collect()),
            Err(error) => eprintln!("Could not look for deleted servers: {error}"),
        }
        Ok(status)
    }

    /// Секрет сервера; `None`, если он не сохранён.
    pub(crate) fn get_secret(
        &self,
        server_id: &str,
        kind: SecretKind,
    ) -> Result<Option<Zeroizing<String>>, AppError> {
        self.credentials.get(server_id, kind)
    }

    /// Все серверы: избранные впереди, дальше по имени.
    pub(crate) fn list_servers(&self) -> Result<Vec<ServerProfile>, AppError> {
        server_list(&*self.connection()?)
    }

    /// Сервер по идентификатору; ошибка, если его уже удалили.
    pub(crate) fn get_server(&self, id: &str) -> Result<ServerProfile, AppError> {
        server_by_id(&*self.connection()?, id)?.ok_or_else(|| "That server no longer exists".into())
    }

    /// Запоминает время удачного подключения.
    pub(crate) fn mark_connected(&self, id: &str) -> Result<(), AppError> {
        self.connection()?
            .execute(
                "UPDATE servers SET last_connected_at = ?2 WHERE id = ?1",
                [id, &Utc::now().to_rfc3339()],
            )
            .map_err(|error| format!("Could not note the time of the connection: {error}"))?;
        Ok(())
    }
}

/// Запрос серверов; столбцы читает по именам [`server_from`].
const SERVERS: &str = "SELECT servers.*, COALESCE(server_notes.notes, '') AS notes
    FROM servers LEFT JOIN server_notes ON server_notes.server_id = servers.id";

/// Все серверы: избранные впереди, дальше по имени.
pub(crate) fn server_list(connection: &Connection) -> Result<Vec<ServerProfile>, AppError> {
    let query = format!("{SERVERS} ORDER BY favorite DESC, name COLLATE NOCASE");
    select(connection, &query, [], server_from)
        .map_err(|error| format!("Could not read servers: {error}").into())
}

/// Сервер по идентификатору; `None`, если его нет.
pub(crate) fn server_by_id(
    connection: &Connection,
    id: &str,
) -> Result<Option<ServerProfile>, AppError> {
    connection
        .query_row(&format!("{SERVERS} WHERE id = ?1"), [id], server_from)
        .optional()
        .map_err(|error| format!("Could not read server: {error}").into())
}

/// Все строки запроса по порядку.
pub(crate) fn select<T>(
    connection: &Connection,
    query: &str,
    values: impl Params,
    read: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    connection
        .prepare(query)?
        .query_map(values, read)?
        .collect()
}

/// Сервер из строки запроса [`SERVERS`].
fn server_from(row: &Row<'_>) -> rusqlite::Result<ServerProfile> {
    let method: String = row.get("auth_method")?;
    let tags: String = row.get("tags_json")?;
    Ok(ServerProfile {
        id: row.get("id")?,
        name: row.get("name")?,
        host: row.get("host")?,
        port: row.get("port")?,
        username: row.get("username")?,
        auth_method: AuthMethod::from_word(&method).unwrap_or_default(),
        key_path: row.get("key_path")?,
        agent_key: row.get("agent_key")?,
        agent_path: row.get("agent_path")?,
        jump_host_id: row.get("jump_host_id")?,
        group_name: row.get("group_name")?,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        favorite: row.get("favorite")?,
        notes: row.get("notes")?,
        card: ServerCard {
            responsible: row.get("responsible")?,
            hosting: row.get("hosting")?,
            backup_place: row.get("backup_place")?,
            backup_checked_on: row.get("backup_checked_on")?,
            caution: row.get("caution")?,
        },
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        last_connected_at: row.get("last_connected_at")?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::models::ServerDraft;
    use rusqlite::params;
    use serde_json::{json, Value};
    use uuid::Uuid;

    /// Хранилище во временной папке, которая удаляется вместе с ним.
    pub(crate) struct TempStore {
        dir: std::path::PathBuf,
        pub(crate) store: Store,
    }

    impl TempStore {
        /// Создаёт пустую базу в новой папке внутри временного каталога системы.
        pub(crate) fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("servmgrbox-test-{}", Uuid::new_v4()));
            let store = Store::open(&dir.join("servmgrbox.db"), &dir.join("vault.bin")).unwrap();
            Self { dir, store }
        }

        /// Открывает ту же базу ещё раз, как после перезапуска приложения.
        pub(crate) fn reopen(&self) -> Store {
            Store::open(&self.dir.join("servmgrbox.db"), &self.dir.join("vault.bin")).unwrap()
        }
    }

    impl TempStore {
        /// Файл хранилища паролей.
        #[cfg(unix)]
        pub(crate) fn vault_path(&self) -> PathBuf {
            self.dir.join("vault.bin")
        }

        /// Ещё одно соединение с той же базой, как у другой программы.
        pub(crate) fn second_connection(&self) -> Connection {
            Connection::open(self.dir.join("servmgrbox.db")).unwrap()
        }
    }

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Черновик нового сервера из полей формы. Секреты пишутся просто строками:
    /// `password`, `keyPassphrase`, `sudoPassword`.
    pub(crate) fn server(fields: Value) -> ServerDraft {
        let mut draft = json!({
            "id": Uuid::new_v4().to_string(),
            "isNew": true,
            "name": "server",
            "host": "server",
            "username": "root",
            "port": 22,
            "secrets": {},
        });
        for (name, value) in fields.as_object().unwrap() {
            if ["password", "keyPassphrase", "sudoPassword"].contains(&name.as_str()) {
                draft["secrets"][name] = json!({ "kind": "set", "value": value });
            } else {
                draft[name] = value.clone();
            }
        }
        serde_json::from_value(draft).unwrap()
    }

    /// Черновик сервера без секретов: для него не нужно открытое хранилище паролей.
    pub(crate) fn draft(name: &str) -> ServerDraft {
        server(json!({
            "name": name,
            "host": "192.0.2.10",
            "authMethod": "privateKey",
            "keyPath": "/keys/id_ed25519",
            "tags": ["#Prod", " web "],
            "notes": "первый сервер",
            "favorite": true,
        }))
    }

    /// Сохраняет сервер и возвращает то, что записано.
    pub(crate) fn save(store: &Store, draft: &ServerDraft) -> ServerProfile {
        crate::servers::save(store, draft).unwrap().server
    }

    /// Паника во время изменения откатывает его и не запирает базу.
    #[test]
    fn a_panic_leaves_the_database_usable_and_unchanged() {
        let temp = TempStore::new();
        crate::crash::survive(|| {
            let mut connection = temp.store.connection().unwrap();
            let change = connection.transaction().unwrap();
            change
                .execute_batch("CREATE TABLE unfinished (id)")
                .unwrap();
            panic!("a test panic");
        });
        let connection = temp.store.connection().unwrap();
        let left: i64 = connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'unfinished'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
    }

    /// Сервер сохраняется, читается после повторного открытия базы и удаляется.
    #[test]
    fn a_server_survives_reopening_the_database() {
        let temp = TempStore::new();
        let saved = save(&temp.store, &draft("alpha"));
        assert_eq!(saved.tags, ["prod", "web"]);

        let reopened = temp.reopen();
        let listed = reopened.list_servers().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, saved.id);
        assert_eq!(listed[0].notes, "первый сервер");
        assert_eq!(listed[0].auth_method, AuthMethod::PrivateKey);
        assert!(listed[0].favorite);

        crate::servers::delete(&reopened, &saved.id).unwrap();
        assert!(reopened.list_servers().unwrap().is_empty());
        assert!(reopened.get_server(&saved.id).is_err());
    }

    /// Каждый столбец сервера попадает в своё поле.
    #[test]
    fn every_column_of_a_server_is_read_into_its_field() {
        let temp = TempStore::new();
        let gate = save(&temp.store, &draft("gate")).id;
        let id = save(&temp.store, &draft("web")).id;
        let connection = temp.store.connection().unwrap();
        connection
            .execute(
                "UPDATE servers SET name = 'n', host = 'h', username = 'u', port = 2222,
                    auth_method = 'agent', key_path = 'k', group_name = 'g', tags_json = '[\"t\"]',
                    favorite = 0, created_at = 'c', updated_at = 'm', last_connected_at = 'l',
                    jump_host_id = ?2, agent_key = 'ak', agent_path = 'ap', responsible = 'r',
                    hosting = 'o', backup_place = 'bp', backup_checked_on = 'bc', caution = 'w'
                 WHERE id = ?1",
                params![id, gate],
            )
            .unwrap();
        drop(connection);
        let read = serde_json::to_value(temp.store.get_server(&id).unwrap()).unwrap();
        assert_eq!(
            read,
            json!({
                "id": id, "name": "n", "host": "h", "username": "u", "port": 2222,
                "authMethod": "agent", "keyPath": "k", "agentKey": "ak", "agentPath": "ap",
                "groupName": "g", "tags": ["t"], "jumpHostId": gate, "notes": "первый сервер",
                "favorite": false, "createdAt": "c", "updatedAt": "m", "lastConnectedAt": "l",
                "card": {
                    "responsible": "r", "hosting": "o", "backupPlace": "bp",
                    "backupCheckedOn": "bc", "caution": "w",
                },
            })
        );
        // Избранный стоит впереди, хотя по имени он дальше.
        let names: Vec<String> = temp
            .store
            .list_servers()
            .unwrap()
            .into_iter()
            .map(|server| server.name)
            .collect();
        assert_eq!(names, ["gate", "n"]);
        temp.store.mark_connected(&id).unwrap();
        let connected = temp.store.get_server(&id).unwrap().last_connected_at;
        assert!(chrono::DateTime::parse_from_rfc3339(&connected.unwrap()).is_ok());
    }

    /// Повреждённый файл называется в ошибке и остаётся нетронутым.
    #[test]
    fn a_damaged_database_is_reported_and_kept() {
        let dir = std::env::temp_dir().join(format!("servmgrbox-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("servmgrbox.db");
        let damaged = b"this is not a database, but it is long enough to be read as one".repeat(20);
        std::fs::write(&path, &damaged).unwrap();
        let result = Store::open(&path, &dir.join("vault.bin")).map(|_| ());
        let kept = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            matches!(&result, Err(StartupError::DatabaseUnreadable { path: named, .. }) if *named == path.display().to_string()),
            "{result:?}"
        );
        assert_eq!(kept, damaged);
    }

    /// База новее приложения не открывается и не меняется ни на байт.
    #[test]
    fn a_newer_database_is_kept_as_it_was() {
        let temp = TempStore::new();
        let path = temp.dir.join("servmgrbox.db");
        temp.store
            .connection()
            .unwrap()
            .execute("UPDATE schema_version SET version = 99", [])
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        let result = Store::open(&path, &temp.dir.join("vault.bin")).map(|_| ());
        assert!(matches!(result, Err(StartupError::DatabaseTooNew { .. })));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
