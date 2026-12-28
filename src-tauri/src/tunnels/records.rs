//! Сохранённые туннели в базе приложения. Вместе с сервером их удаляет сама база.

use crate::storage::{select, Store};
use crate::tunnels::{TunnelConfig, TunnelKind};
use crate::AppError;
use rusqlite::types::Type;
use rusqlite::{params, OptionalExtension, Row};

/// Туннели сервера по имени.
pub(crate) fn list(store: &Store, server_id: &str) -> Result<Vec<TunnelConfig>, AppError> {
    select(
        &*store.connection()?,
        "SELECT * FROM tunnels WHERE server_id = ?1 ORDER BY name COLLATE NOCASE",
        [server_id],
        from_row,
    )
    .map_err(|error| format!("Could not read tunnels: {error}").into())
}

/// Туннель по идентификатору; ошибка, если его уже удалили.
pub(crate) fn get(store: &Store, id: &str) -> Result<TunnelConfig, AppError> {
    store
        .connection()?
        .query_row("SELECT * FROM tunnels WHERE id = ?1", [id], from_row)
        .optional()
        .map_err(|error| format!("Could not read tunnel: {error}"))?
        .ok_or_else(|| "That tunnel no longer exists".into())
}

/// Записывает туннель, уже проверенный [`super::check()`]. Туннель с тем же
/// идентификатором заменяется, но к другому серверу не переходит.
pub(super) fn write(store: &Store, tunnel: &TunnelConfig) -> Result<(), AppError> {
    store.get_server(&tunnel.server_id)?;
    store
        .connection()?
        .execute(
            "INSERT INTO tunnels
                (id, server_id, name, kind, bind_host, bind_port, target_host, target_port)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (id) DO UPDATE SET
                name = excluded.name, kind = excluded.kind,
                bind_host = excluded.bind_host, bind_port = excluded.bind_port,
                target_host = excluded.target_host, target_port = excluded.target_port",
            params![
                tunnel.id,
                tunnel.server_id,
                tunnel.name,
                tunnel.kind.word(),
                tunnel.bind_host,
                tunnel.bind_port,
                tunnel.target_host,
                tunnel.target_port
            ],
        )
        .map_err(|error| format!("Could not save tunnel: {error}"))?;
    Ok(())
}

/// Стирает запись о туннеле.
pub(super) fn erase(store: &Store, id: &str) -> Result<(), AppError> {
    store
        .connection()?
        .execute("DELETE FROM tunnels WHERE id = ?1", [id])
        .map_err(|error| format!("Could not delete tunnel: {error}"))?;
    Ok(())
}

/// Туннель из строки таблицы. Незнакомый вид — ошибка: туннель другого вида
/// открыл бы не то.
fn from_row(row: &Row<'_>) -> rusqlite::Result<TunnelConfig> {
    let word: String = row.get("kind")?;
    let kind = TunnelKind::from_word(&word).ok_or_else(|| {
        let reason = format!("unknown tunnel kind {word}").into();
        rusqlite::Error::FromSqlConversionFailure(3, Type::Text, reason)
    })?;
    Ok(TunnelConfig {
        id: row.get("id")?,
        server_id: row.get("server_id")?,
        name: row.get("name")?,
        kind,
        bind_host: row.get("bind_host")?,
        bind_port: row.get("bind_port")?,
        target_host: row.get("target_host")?,
        target_port: row.get("target_port")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::{save, server, TempStore};
    use serde_json::json;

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
        let read = list(&temp.store, &server).unwrap();
        let words: Vec<&str> = read.iter().map(|tunnel| tunnel.kind.word()).collect();
        assert_eq!(words, ["local", "remote", "socks"]);
        let mut changed = read[0].clone();
        changed.bind_port = 8080;
        write(&temp.store, &changed).unwrap();
        assert_eq!(get(&temp.store, "local").unwrap(), changed);
        insert("odd", "udp");
        assert!(get(&temp.store, "odd").is_err());
        erase(&temp.store, "odd").unwrap();
        assert_eq!(list(&temp.store, &server).unwrap().len(), 3);
    }
}
