use crate::credentials::CredentialStore;
use crate::migrations::{self, UpgradeError};
use crate::models::{
    AuthMethod, ServerDraft, ServerProfile, StartupError, TunnelConfig, TunnelKind,
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use uuid::Uuid;

#[derive(Clone)]
pub struct Store {
    connection: Arc<Mutex<Connection>>,
    credentials: CredentialStore,
    /// Файл с ключами серверов; `None`, если домашний каталог не найден.
    known_hosts: Option<PathBuf>,
}

impl Store {
    /// Файл с ключами серверов, общий с OpenSSH.
    pub(crate) fn known_hosts_path(&self) -> Result<&Path, String> {
        self.known_hosts.as_deref().ok_or_else(|| {
            "Could not locate your home directory for SSH host verification".to_string()
        })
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
                detail,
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
    pub(crate) fn connection(&self) -> Result<MutexGuard<'_, Connection>, String> {
        self.connection
            .lock()
            .map_err(|_| "servmgrbox database lock was poisoned".to_string())
    }

    pub fn credential_status(&self) -> crate::models::CredentialStatus {
        self.credentials.status()
    }

    pub fn unlock_credentials(
        &self,
        password: &str,
    ) -> Result<crate::models::CredentialStatus, String> {
        self.credentials.unlock(password)
    }

    pub fn change_master_password(
        &self,
        current: &str,
        new: &str,
    ) -> Result<crate::models::CredentialStatus, String> {
        self.credentials.change_master_password(current, new)
    }

    pub fn reset_credentials(&self, password: &str) -> Result<(), String> {
        self.credentials.reset(password)
    }

    pub(crate) fn get_secret(&self, server_id: &str, slot: &str) -> Result<Option<String>, String> {
        self.credentials.get(server_id, slot)
    }

    pub fn list_servers(&self) -> Result<Vec<ServerProfile>, String> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare(
                "SELECT id, name, host, username, port, auth_method, key_path, group_name,
                        tags_json, favorite, created_at, updated_at, last_connected_at,
                        jump_host_id,
                        COALESCE((SELECT notes FROM server_notes WHERE server_id = servers.id), '')
                 FROM servers ORDER BY favorite DESC, name COLLATE NOCASE ASC",
            )
            .map_err(|error| format!("Could not read servers: {error}"))?;
        let rows = statement
            .query_map([], row_to_server)
            .map_err(|error| format!("Could not read servers: {error}"))?;
        rows.map(|row| row.map_err(|error| format!("Could not decode server: {error}")))
            .collect()
    }

    pub fn get_server(&self, id: &str) -> Result<ServerProfile, String> {
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT id, name, host, username, port, auth_method, key_path, group_name,
                        tags_json, favorite, created_at, updated_at, last_connected_at,
                        jump_host_id,
                        COALESCE((SELECT notes FROM server_notes WHERE server_id = servers.id), '')
                 FROM servers WHERE id = ?1",
                [id],
                row_to_server,
            )
            .optional()
            .map_err(|error| format!("Could not read server: {error}"))?
            .ok_or_else(|| "That server no longer exists".to_string())
    }

    pub fn save_server(&self, draft: &ServerDraft) -> Result<ServerProfile, String> {
        let name = required(&draft.name, "server name")?;
        let host = required(&draft.host, "host")?;
        let username = required(&draft.username, "username")?;
        if !(1..=u16::MAX as u32).contains(&draft.port) {
            return Err("Port must be between 1 and 65535".to_string());
        }
        let port = draft.port as u16;
        let now = Utc::now().to_rfc3339();
        let id = draft
            .id
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let jump_host_id = draft
            .jump_host_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        self.validate_jump_host(&id, jump_host_id)?;
        let existing = self.get_server(&id).ok();
        let created_at = existing
            .as_ref()
            .map(|server| server.created_at.clone())
            .unwrap_or_else(|| now.clone());
        let tags: Vec<String> = draft
            .tags
            .iter()
            .map(|tag| tag.trim().trim_start_matches('#').to_lowercase())
            .filter(|tag| !tag.is_empty())
            .collect();
        let tags_json = serde_json::to_string(&tags).map_err(|error| error.to_string())?;
        if draft.notes.len() > 100_000 {
            return Err("Server notes are limited to 100 KB".to_string());
        }
        let auth_method = match draft.auth_method {
            AuthMethod::Password => "password",
            AuthMethod::PrivateKey => "privateKey",
        };
        let is_new = existing.is_none();
        let has_new_secret = [
            draft.password.as_deref(),
            draft.key_passphrase.as_deref(),
            draft.sudo_password.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|secret| !secret.is_empty());
        let updates_existing_credentials = !is_new
            && (draft.password.is_some()
                || draft.key_passphrase.is_some()
                || draft.sudo_password.is_some());
        let clears_possible_stale_credentials = is_new && draft.id.is_some();
        let updates_credentials =
            has_new_secret || updates_existing_credentials || clears_possible_stale_credentials;
        if updates_credentials {
            self.credentials.ensure_unlocked()?;
        }
        let connection = self.connection()?;
        connection
            .execute(
                "INSERT INTO servers
                    (id, name, host, username, port, auth_method, key_path, group_name,
                     tags_json, favorite, created_at, updated_at, last_connected_at, jump_host_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    host = excluded.host,
                    username = excluded.username,
                    port = excluded.port,
                    auth_method = excluded.auth_method,
                    key_path = excluded.key_path,
                    group_name = excluded.group_name,
                    tags_json = excluded.tags_json,
                    favorite = excluded.favorite,
                    jump_host_id = excluded.jump_host_id,
                    updated_at = excluded.updated_at",
                params![
                    id,
                    name,
                    host,
                    username,
                    port,
                    auth_method,
                    draft.key_path.as_deref(),
                    draft
                        .group_name
                        .as_deref()
                        .filter(|value| !value.trim().is_empty()),
                    tags_json,
                    draft.favorite,
                    created_at,
                    now,
                    existing
                        .as_ref()
                        .and_then(|server| server.last_connected_at.as_deref()),
                    jump_host_id,
                ],
            )
            .map_err(|error| format!("Could not save server: {error}"))?;
        connection
            .execute(
                "INSERT INTO server_notes(server_id, notes, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(server_id) DO UPDATE SET notes=excluded.notes, updated_at=excluded.updated_at",
                params![id, draft.notes, now],
            )
            .map_err(|error| format!("Could not save server notes: {error}"))?;
        drop(connection);

        if updates_credentials {
            self.credentials.update_server(
                &id,
                is_new,
                draft.password.as_deref(),
                draft.key_passphrase.as_deref(),
                draft.sudo_password.as_deref(),
            )?;
        }
        self.get_server(&id)
    }

    fn validate_jump_host(
        &self,
        server_id: &str,
        jump_host_id: Option<&str>,
    ) -> Result<(), String> {
        let Some(mut current_id) = jump_host_id.map(str::to_string) else {
            return Ok(());
        };
        let mut visited = std::collections::HashSet::new();
        visited.insert(server_id.to_string());
        loop {
            if !visited.insert(current_id.clone()) {
                return Err("Bastion profiles cannot contain a connection cycle".to_string());
            }
            let profile = self
                .get_server(&current_id)
                .map_err(|_| "The selected bastion profile no longer exists".to_string())?;
            let Some(next) = profile.jump_host_id else {
                return Ok(());
            };
            current_id = next;
        }
    }

    pub fn delete_server(&self, id: &str) -> Result<(), String> {
        self.credentials.remove_server(id)?;
        let connection = self.connection()?;
        connection
            .execute("DELETE FROM servers WHERE id = ?1", [id])
            .map_err(|error| format!("Could not delete server: {error}"))?;
        Ok(())
    }

    pub fn duplicate_server(&self, id: &str) -> Result<ServerProfile, String> {
        let source = self.get_server(id)?;
        let draft = ServerDraft {
            id: None,
            name: format!("{} copy", source.name),
            host: source.host,
            username: source.username,
            port: source.port.into(),
            auth_method: source.auth_method,
            key_path: source.key_path,
            jump_host_id: source.jump_host_id,
            group_name: source.group_name,
            tags: source.tags,
            notes: source.notes,
            favorite: false,
            password: self.get_secret(id, "password")?,
            key_passphrase: self.get_secret(id, "key-passphrase")?,
            sudo_password: self.get_secret(id, "sudo-password")?,
        };
        self.save_server(&draft)
    }

    pub fn mark_connected(&self, id: &str) -> Result<(), String> {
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
    pub fn list_saved_commands(
        &self,
        server_id: &str,
    ) -> Result<Vec<crate::models::SavedCommand>, String> {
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
        rows.map(|row| row.map_err(|error| format!("Could not decode saved command: {error}")))
            .collect()
    }

    /// Записывает команду; поля уже проверил `saved_commands::check`.
    pub fn save_saved_command(
        &self,
        input: &crate::models::SavedCommandInput,
    ) -> Result<crate::models::SavedCommand, String> {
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
    pub fn delete_saved_command(&self, id: &str) -> Result<(), String> {
        let connection = self.connection()?;
        connection
            .execute("DELETE FROM saved_commands WHERE id = ?1", [id])
            .map_err(|error| format!("Could not delete command: {error}"))?;
        Ok(())
    }

    /// Сохранённые туннели сервера по имени.
    pub fn list_tunnels(&self, server_id: &str) -> Result<Vec<TunnelConfig>, String> {
        let connection = self.connection()?;
        let mut statement = connection
            .prepare(&format!(
                "SELECT {TUNNEL_COLUMNS} FROM tunnels WHERE server_id=?1 ORDER BY name COLLATE NOCASE"
            ))
            .map_err(|error| format!("Could not read tunnels: {error}"))?;
        let rows = statement
            .query_map([server_id], tunnel_from)
            .map_err(|error| format!("Could not read tunnels: {error}"))?;
        rows.map(|row| row.map_err(|error| format!("Could not decode tunnel: {error}")))
            .collect()
    }

    /// Туннель по идентификатору; ошибка, если его уже удалили.
    pub fn get_tunnel(&self, id: &str) -> Result<TunnelConfig, String> {
        let connection = self.connection()?;
        connection
            .query_row(
                &format!("SELECT {TUNNEL_COLUMNS} FROM tunnels WHERE id=?1"),
                [id],
                tunnel_from,
            )
            .optional()
            .map_err(|error| format!("Could not read tunnel: {error}"))?
            .ok_or_else(|| "That tunnel no longer exists".to_string())
    }

    /// Записывает туннель, уже проверенный `tunnels::check`. Туннель с тем же
    /// идентификатором заменяется, но к другому серверу не переходит.
    pub fn save_tunnel(&self, tunnel: &TunnelConfig) -> Result<(), String> {
        self.get_server(&tunnel.server_id)?;
        let connection = self.connection()?;
        connection.execute("INSERT INTO tunnels(id,server_id,name,kind,bind_host,bind_port,target_host,target_port) VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET name=excluded.name,kind=excluded.kind,bind_host=excluded.bind_host,bind_port=excluded.bind_port,target_host=excluded.target_host,target_port=excluded.target_port", params![tunnel.id,tunnel.server_id,tunnel.name,tunnel.kind.word(),tunnel.bind_host,tunnel.bind_port,tunnel.target_host,tunnel.target_port])
            .map_err(|error| format!("Could not save tunnel: {error}"))?;
        Ok(())
    }

    /// Удаляет туннель; работающий надо остановить раньше.
    pub fn delete_tunnel(&self, id: &str) -> Result<(), String> {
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

fn required(value: &str, label: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("Enter a {label}"));
    }
    Ok(value.to_string())
}

fn row_to_server(row: &rusqlite::Row<'_>) -> rusqlite::Result<ServerProfile> {
    let auth_method: String = row.get(5)?;
    let tags_json: String = row.get(8)?;
    Ok(ServerProfile {
        id: row.get(0)?,
        name: row.get(1)?,
        host: row.get(2)?,
        username: row.get(3)?,
        port: row.get(4)?,
        auth_method: if auth_method == "privateKey" {
            AuthMethod::PrivateKey
        } else {
            AuthMethod::Password
        },
        key_path: row.get(6)?,
        group_name: row.get(7)?,
        tags: serde_json::from_str(&tags_json).unwrap_or_default(),
        jump_host_id: row.get(13)?,
        notes: row.get(14)?,
        favorite: row.get::<_, i64>(9)? != 0,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        last_connected_at: row.get(12)?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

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

    impl Drop for TempStore {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Черновик сервера без секретов: для него не нужно открытое хранилище паролей.
    pub(crate) fn draft(name: &str) -> ServerDraft {
        serde_json::from_value(serde_json::json!({
            "name": name,
            "host": "192.0.2.10",
            "username": "root",
            "port": 22,
            "authMethod": "privateKey",
            "keyPath": "/keys/id_ed25519",
            "tags": ["#Prod", " web "],
            "notes": "первый сервер",
            "favorite": true,
        }))
        .unwrap()
    }

    /// Туннели, записанные прежними версиями, читаются, а незнакомый вид не
    /// выдаётся за известный.
    #[test]
    fn tunnels_of_every_kind_are_kept() {
        let temp = TempStore::new();
        let draft = serde_json::from_value(serde_json::json!({
            "name": "server", "host": "h", "username": "u", "port": 22,
        }))
        .unwrap();
        let server = temp.store.save_server(&draft).unwrap().id;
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
        let saved = temp.store.save_server(&draft("alpha")).unwrap();
        assert_eq!(saved.tags, ["prod", "web"]);

        let reopened = temp.reopen();
        let listed = reopened.list_servers().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, saved.id);
        assert_eq!(listed[0].notes, "первый сервер");
        assert_eq!(listed[0].auth_method, AuthMethod::PrivateKey);
        assert!(listed[0].favorite);

        reopened.delete_server(&saved.id).unwrap();
        assert!(reopened.list_servers().unwrap().is_empty());
        assert!(reopened.get_server(&saved.id).is_err());
    }

    /// Порт вне диапазона отклоняется, и в базу ничего не попадает.
    #[test]
    fn a_port_out_of_range_is_refused() {
        let temp = TempStore::new();
        let mut bad = draft("beta");
        bad.port = 70_000;
        assert!(temp.store.save_server(&bad).is_err());
        assert!(temp.store.list_servers().unwrap().is_empty());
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
