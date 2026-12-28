//! База приложения и хранилище паролей рядом с ней.

use crate::credentials::{CredentialStore, SecretKind};
use crate::migrations::{self, UpgradeError};
use crate::models::{
    AuthMethod, CredentialStatus, ServerCard, ServerProfile, StartupError, TunnelConfig, TunnelKind,
};
use crate::AppError;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use uuid::Uuid;
use zeroize::Zeroizing;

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
            .ok_or_else(|| {
                "Could not locate your home directory for SSH host verification".to_string()
            })
            .map_err(AppError::from)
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
        let now = Utc::now().to_rfc3339();
        let connection = self.connection()?;
        connection
            .execute(
                "UPDATE servers SET last_connected_at = ?1 WHERE id = ?2",
                params![now, id],
            )
            .map_err(|error| format!("Could not update connection history: {error}"))?;
        Ok(())
    }

    /// Команды этого сервера и общие для всех, по имени.
    pub(crate) fn list_saved_commands(
        &self,
        server_id: &str,
    ) -> Result<Vec<crate::models::SavedCommand>, AppError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT id, server_id, name, command, as_root, ask FROM saved_commands WHERE server_id IS NULL OR server_id = ?1 ORDER BY name COLLATE NOCASE"
        ).map_err(|error| format!("Could not read saved commands: {error}"))?;
        let rows = statement
            .query_map([server_id], |row| {
                Ok(crate::models::SavedCommand {
                    id: row.get(0)?,
                    server_id: row.get(1)?,
                    name: row.get(2)?,
                    command: row.get(3)?,
                    as_root: row.get(4)?,
                    ask: row.get(5)?,
                })
            })
            .map_err(|error| format!("Could not read saved commands: {error}"))?;
        rows.map(|row| {
            row.map_err(|error| format!("Could not decode saved command: {error}").into())
        })
        .collect()
    }

    /// Записывает команду; поля уже проверил `saved_commands::check`.
    pub(crate) fn save_saved_command(
        &self,
        input: &crate::models::SavedCommandInput,
    ) -> Result<crate::models::SavedCommand, AppError> {
        if let Some(server_id) = input.server_id.as_deref() {
            self.get_server(server_id)?;
        }
        let id = input
            .id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let connection = self.connection()?;
        connection.execute(
            "INSERT INTO saved_commands(id, server_id, name, command, as_root, ask) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(id) DO UPDATE SET server_id=excluded.server_id, name=excluded.name, command=excluded.command, as_root=excluded.as_root, ask=excluded.ask",
            params![id, input.server_id, input.name, input.command, input.as_root, input.ask],
        ).map_err(|error| format!("Could not save command: {error}"))?;
        Ok(crate::models::SavedCommand {
            id,
            server_id: input.server_id.clone(),
            name: input.name.clone(),
            command: input.command.clone(),
            as_root: input.as_root,
            ask: input.ask,
        })
    }

    /// Удаляет команду у всех серверов, где она видна.
    pub(crate) fn delete_saved_command(&self, id: &str) -> Result<(), AppError> {
        let connection = self.connection()?;
        connection
            .execute("DELETE FROM saved_commands WHERE id = ?1", [id])
            .map_err(|error| format!("Could not delete command: {error}"))?;
        Ok(())
    }

    /// Сохранённые туннели сервера по имени.
    pub(crate) fn list_tunnels(&self, server_id: &str) -> Result<Vec<TunnelConfig>, AppError> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare(&format!(
                "SELECT {TUNNEL_COLUMNS} FROM tunnels WHERE server_id=?1 ORDER BY name COLLATE NOCASE"
            ))
            .map_err(|error| format!("Could not read tunnels: {error}"))?;
        let rows = statement
            .query_map([server_id], tunnel_from)
            .map_err(|error| format!("Could not read tunnels: {error}"))?;
        rows.map(|row| row.map_err(|error| format!("Could not decode tunnel: {error}").into()))
            .collect()
    }

    /// Туннель по идентификатору; ошибка, если его уже удалили.
    pub(crate) fn get_tunnel(&self, id: &str) -> Result<TunnelConfig, AppError> {
        let connection = self.connection()?;
        connection
            .query_row(
                &format!("SELECT {TUNNEL_COLUMNS} FROM tunnels WHERE id=?1"),
                [id],
                tunnel_from,
            )
            .optional()
            .map_err(|error| format!("Could not read tunnel: {error}"))?
            .ok_or_else(|| "That tunnel no longer exists".into())
    }

    /// Записывает туннель, уже проверенный `tunnels::check`. Туннель с тем же
    /// идентификатором заменяется, но к другому серверу не переходит.
    pub(crate) fn save_tunnel(&self, tunnel: &TunnelConfig) -> Result<(), AppError> {
        self.get_server(&tunnel.server_id)?;
        let connection = self.connection()?;
        connection.execute("INSERT INTO tunnels(id,server_id,name,kind,bind_host,bind_port,target_host,target_port) VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET name=excluded.name,kind=excluded.kind,bind_host=excluded.bind_host,bind_port=excluded.bind_port,target_host=excluded.target_host,target_port=excluded.target_port", params![tunnel.id,tunnel.server_id,tunnel.name,tunnel.kind.word(),tunnel.bind_host,tunnel.bind_port,tunnel.target_host,tunnel.target_port])
            .map_err(|error| format!("Could not save tunnel: {error}"))?;
        Ok(())
    }

    /// Удаляет туннель; работающий надо остановить раньше.
    pub(crate) fn delete_tunnel(&self, id: &str) -> Result<(), AppError> {
        let connection = self.connection()?;
        connection
            .execute("DELETE FROM tunnels WHERE id=?1", [id])
            .map_err(|error| format!("Could not delete tunnel: {error}"))?;
        Ok(())
    }
}

/// Столбцы туннеля в порядке, который читает `tunnel_from`.
const TUNNEL_COLUMNS: &str =
    "id, server_id, name, kind, bind_host, bind_port, target_host, target_port";

/// Туннель из строки таблицы.
fn tunnel_from(row: &rusqlite::Row<'_>) -> rusqlite::Result<TunnelConfig> {
    let word: String = row.get(3)?;
    let kind = TunnelKind::from_word(&word).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            3,
            rusqlite::types::Type::Text,
            format!("unknown tunnel kind {word}").into(),
        )
    })?;
    Ok(TunnelConfig {
        id: row.get(0)?,
        server_id: row.get(1)?,
        name: row.get(2)?,
        kind,
        bind_host: row.get(4)?,
        bind_port: row.get(5)?,
        target_host: row.get(6)?,
        target_port: row.get(7)?,
    })
}

/// Столбцы сервера в том порядке, в котором их читает [`row_to_server`].
const SERVER_COLUMNS: &str = "id, name, host, username, port, auth_method, key_path, group_name,
    tags_json, favorite, created_at, updated_at, last_connected_at, jump_host_id,
    COALESCE((SELECT notes FROM server_notes WHERE server_id = servers.id), ''),
    agent_key, agent_path,
    responsible, hosting, backup_place, backup_checked_on, caution";

/// Все серверы: избранные впереди, дальше по имени.
pub(crate) fn server_list(connection: &Connection) -> Result<Vec<ServerProfile>, AppError> {
    let failure = |error| format!("Could not read servers: {error}");
    let mut statement = connection
        .prepare(&format!(
            "SELECT {SERVER_COLUMNS} FROM servers ORDER BY favorite DESC, name COLLATE NOCASE ASC"
        ))
        .map_err(failure)?;
    let rows = statement.query_map([], row_to_server).map_err(failure)?;
    rows.collect::<Result<_, _>>()
        .map_err(failure)
        .map_err(AppError::from)
}

/// Сервер по идентификатору; `None`, если его нет.
pub(crate) fn server_by_id(
    connection: &Connection,
    id: &str,
) -> Result<Option<ServerProfile>, AppError> {
    connection
        .query_row(
            &format!("SELECT {SERVER_COLUMNS} FROM servers WHERE id = ?1"),
            [id],
            row_to_server,
        )
        .optional()
        .map_err(|error| format!("Could not read server: {error}").into())
}

/// Сервер из строки с [`SERVER_COLUMNS`].
fn row_to_server(row: &rusqlite::Row<'_>) -> rusqlite::Result<ServerProfile> {
    let auth_method: String = row.get(5)?;
    let tags_json: String = row.get(8)?;
    Ok(ServerProfile {
        id: row.get(0)?,
        name: row.get(1)?,
        host: row.get(2)?,
        username: row.get(3)?,
        port: row.get(4)?,
        auth_method: match auth_method.as_str() {
            "privateKey" => AuthMethod::PrivateKey,
            "agent" => AuthMethod::Agent,
            _ => AuthMethod::Password,
        },
        key_path: row.get(6)?,
        agent_key: row.get(15)?,
        agent_path: row.get(16)?,
        group_name: row.get(7)?,
        tags: serde_json::from_str(&tags_json).unwrap_or_default(),
        jump_host_id: row.get(13)?,
        notes: row.get(14)?,
        card: ServerCard {
            responsible: row.get(17)?,
            hosting: row.get(18)?,
            backup_place: row.get(19)?,
            backup_checked_on: row.get(20)?,
            caution: row.get(21)?,
        },
        favorite: row.get::<_, i64>(9)? != 0,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        last_connected_at: row.get(12)?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::models::ServerDraft;
    use serde_json::{json, Value};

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

    /// Туннели, записанные прежними версиями, читаются, а незнакомый вид не
    /// выдаётся за известный.
    #[test]
    fn tunnels_of_every_kind_are_kept() {
        let temp = TempStore::new();
        let server = save(&temp.store, &server(json!({}))).id;
        let insert = |id: &str, kind: &str| {
            temp.store
                .connection()
                .unwrap()
                .execute(
                    "INSERT INTO tunnels VALUES(?1,?2,?1,?3,'127.0.0.1',1080,'',1)",
                    params![id, server, kind],
                )
                .unwrap();
        };
        for kind in ["local", "remote", "socks"] {
            insert(kind, kind);
        }
        let read = temp.store.list_tunnels(&server).unwrap();
        let words: Vec<&str> = read.iter().map(|tunnel| tunnel.kind.word()).collect();
        assert_eq!(words, ["local", "remote", "socks"]);
        let mut changed = read[0].clone();
        changed.bind_port = 8080;
        temp.store.save_tunnel(&changed).unwrap();
        assert_eq!(temp.store.get_tunnel("local").unwrap(), changed);
        insert("odd", "udp");
        assert!(temp.store.get_tunnel("odd").is_err());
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
