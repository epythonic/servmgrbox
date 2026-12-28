//! Сохранённые команды в базе приложения. Команды сервера удаляет вместе с ним
//! сама база; общие остаются.

use crate::saved_commands::{SavedCommand, SavedCommandInput};
use crate::storage::{select, Store};
use crate::AppError;
use rusqlite::{params, Row};
use uuid::Uuid;

/// Команды этого сервера и общие для всех, по имени.
pub(crate) fn list(store: &Store, server_id: &str) -> Result<Vec<SavedCommand>, AppError> {
    select(
        &*store.connection()?,
        "SELECT * FROM saved_commands WHERE server_id IS NULL OR server_id = ?1
         ORDER BY name COLLATE NOCASE",
        [server_id],
        from_row,
    )
    .map_err(|error| format!("Could not read saved commands: {error}").into())
}

/// Записывает команду; поля уже проверил [`super::check`]. Новая получает
/// идентификатор.
pub(super) fn write(store: &Store, input: SavedCommandInput) -> Result<SavedCommand, AppError> {
    if let Some(server_id) = &input.server_id {
        store.get_server(server_id)?;
    }
    let known = input.id.filter(|id| !id.trim().is_empty());
    let command = SavedCommand {
        id: known.unwrap_or_else(|| Uuid::new_v4().to_string()),
        server_id: input.server_id,
        name: input.name,
        command: input.command,
        as_root: input.as_root,
        ask: input.ask,
    };
    store
        .connection()?
        .execute(
            "INSERT INTO saved_commands (id, server_id, name, command, as_root, ask)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (id) DO UPDATE SET
                server_id = excluded.server_id, name = excluded.name,
                command = excluded.command, as_root = excluded.as_root, ask = excluded.ask",
            params![
                command.id,
                command.server_id,
                command.name,
                command.command,
                command.as_root,
                command.ask
            ],
        )
        .map_err(|error| format!("Could not save command: {error}"))?;
    Ok(command)
}

/// Удаляет команду у всех серверов, где она видна. Идущий запуск не прерывается.
pub(crate) fn delete(store: &Store, id: &str) -> Result<(), AppError> {
    store
        .connection()?
        .execute("DELETE FROM saved_commands WHERE id = ?1", [id])
        .map_err(|error| format!("Could not delete command: {error}"))?;
    Ok(())
}

/// Команда из строки таблицы.
fn from_row(row: &Row<'_>) -> rusqlite::Result<SavedCommand> {
    Ok(SavedCommand {
        id: row.get("id")?,
        server_id: row.get("server_id")?,
        name: row.get("name")?,
        command: row.get("command")?,
        as_root: row.get("as_root")?,
        ask: row.get("ask")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::{draft, save, TempStore};

    /// Команда видна у своего сервера, общая — у всех; повторное сохранение её
    /// меняет, а чужого сервера не выдумывает.
    #[test]
    fn a_saved_command_is_kept_changed_and_deleted() {
        let temp = TempStore::new();
        let store = &temp.store;
        let own = save(store, &draft("own")).id;
        let other = save(store, &draft("other")).id;
        let input = |id: Option<&str>, server_id: Option<&str>, name: &str| SavedCommandInput {
            id: id.map(str::to_string),
            server_id: server_id.map(str::to_string),
            name: name.to_string(),
            command: format!("echo {name}"),
            as_root: true,
            ask: false,
        };
        let names = |server: &str| -> Vec<String> {
            let listed = list(store, server).unwrap();
            listed.into_iter().map(|command| command.name).collect()
        };
        let saved = write(store, input(None, Some(&own), "b")).unwrap();
        write(store, input(Some(" "), None, "A")).unwrap();
        assert_eq!(names(&own), ["A", "b"]);
        assert_eq!(names(&other), ["A"]);
        assert_eq!(list(store, &own).unwrap()[1], saved);
        assert_eq!((saved.as_root, saved.ask), (true, false));

        let changed = write(store, input(Some(&saved.id), None, "c")).unwrap();
        assert_eq!((changed.id.as_str(), changed.server_id), (&*saved.id, None));
        assert_eq!(names(&other), ["A", "c"]);
        assert!(write(store, input(None, Some("gone"), "d")).is_err());

        delete(store, &saved.id).unwrap();
        assert_eq!(names(&own), ["A"]);
    }
}
