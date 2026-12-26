//! Рабочее место: открытые вкладки и настройки приложения.
//!
//! Хранится в базе рядом с серверами, поэтому вкладка исчезает вместе с
//! сервером. Здесь только то, что нужно для вида окна: ни паролей, ни текста
//! с серверов. Какие бывают разделы, знает интерфейс; бэкенд проверяет лишь
//! форму их имён.

use crate::models::{AppSettings, WorkspaceState, WorkspaceTab};
use crate::storage::Store;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};

/// Больше вкладок не сохраняется: столько не откроет никто, а запрос с
/// ошибкой не раздует базу.
const MAX_TABS: usize = 200;
/// Больше групп в дереве не бывает.
const MAX_GROUPS: usize = 50;
/// Масштаб в процентах, который умеет показать окно.
const SCALE_RANGE: std::ops::RangeInclusive<u32> = 50..=300;
/// Высота нижней панели, при которой её ещё видно и которая бывает на экранах.
const DOCK_RANGE: std::ops::RangeInclusive<u32> = 100..=5000;

/// Ключ активной вкладки в таблице `app_settings`.
const ACTIVE_SERVER: &str = "activeServerId";

/// Вкладки по порядку и активная вкладка. Если активного сервера уже нет,
/// активной вкладки тоже нет.
pub fn load(store: &Store) -> Result<WorkspaceState, String> {
    let connection = store.connection()?;
    let mut statement = connection
        .prepare("SELECT server_id, section FROM workspace_tabs ORDER BY position")
        .map_err(read_error)?;
    let tabs = statement
        .query_map([], |row| {
            Ok(WorkspaceTab {
                server_id: row.get(0)?,
                section: row.get(1)?,
            })
        })
        .and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>)
        .map_err(read_error)?;
    let active_server_id = setting::<String>(&connection, ACTIVE_SERVER)?
        .filter(|id| tabs.iter().any(|tab| tab.server_id == *id));
    Ok(WorkspaceState {
        tabs,
        active_server_id,
    })
}

/// Заменяет сохранённые вкладки целиком. Сервер, которого уже нет, и вторая
/// вкладка того же сервера пропускаются.
pub fn save(store: &Store, state: &WorkspaceState) -> Result<(), String> {
    if state.tabs.len() > MAX_TABS {
        return Err("Too many workspace tabs".to_string());
    }
    for tab in &state.tabs {
        require_identifier(&tab.section)?;
    }
    let mut connection = store.connection()?;
    let transaction = connection.transaction().map_err(write_error)?;
    transaction
        .execute("DELETE FROM workspace_tabs", [])
        .map_err(write_error)?;
    for (position, tab) in (0_u32..).zip(&state.tabs) {
        transaction
            .execute(
                "INSERT OR IGNORE INTO workspace_tabs(server_id, position, section)
                 SELECT id, ?2, ?3 FROM servers WHERE id = ?1",
                params![tab.server_id, position, tab.section],
            )
            .map_err(write_error)?;
    }
    put_setting(&transaction, ACTIVE_SERVER, state.active_server_id.as_ref())?;
    transaction.commit().map_err(write_error)
}

/// Настройки приложения. То, что не сохранялось или не читается, — `None`.
pub fn load_settings(store: &Store) -> Result<AppSettings, String> {
    let connection = store.connection()?;
    Ok(AppSettings {
        language: setting(&connection, "language")?,
        theme: setting(&connection, "theme")?,
        scale: setting(&connection, "scale")?.filter(|scale| SCALE_RANGE.contains(scale)),
        sidebar_collapsed: setting(&connection, "sidebarCollapsed")?,
        expanded_groups: setting(&connection, "expandedGroups")?,
        dock_height: setting(&connection, "dockHeight")?
            .filter(|height| DOCK_RANGE.contains(height)),
    })
}

/// Заменяет настройки целиком; `None` стирает сохранённое значение.
pub fn save_settings(store: &Store, settings: &AppSettings) -> Result<(), String> {
    if settings
        .scale
        .is_some_and(|scale| !SCALE_RANGE.contains(&scale))
    {
        return Err("Interface scale is out of range".to_string());
    }
    if settings
        .dock_height
        .is_some_and(|height| !DOCK_RANGE.contains(&height))
    {
        return Err("Dock height is out of range".to_string());
    }
    if let Some(groups) = &settings.expanded_groups {
        if groups.len() > MAX_GROUPS {
            return Err("Too many expanded groups".to_string());
        }
        for group in groups {
            require_identifier(group)?;
        }
    }
    let mut connection = store.connection()?;
    let transaction = connection.transaction().map_err(write_error)?;
    put_setting(&transaction, "language", settings.language.as_ref())?;
    put_setting(&transaction, "theme", settings.theme.as_ref())?;
    put_setting(&transaction, "scale", settings.scale.as_ref())?;
    put_setting(
        &transaction,
        "sidebarCollapsed",
        settings.sidebar_collapsed.as_ref(),
    )?;
    put_setting(
        &transaction,
        "expandedGroups",
        settings.expanded_groups.as_ref(),
    )?;
    put_setting(&transaction, "dockHeight", settings.dock_height.as_ref())?;
    transaction.commit().map_err(write_error)
}

/// Одно значение из `app_settings`. Значение, которого эта версия не
/// понимает, равносильно отсутствующему: его могла записать другая версия.
fn setting<T: DeserializeOwned>(connection: &Connection, key: &str) -> Result<Option<T>, String> {
    let value: Option<String> = connection
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            [key],
            |row| row.get(0),
        )
        .optional()
        .map_err(read_error)?;
    Ok(value.and_then(|value| serde_json::from_str(&value).ok()))
}

/// Записывает значение в виде JSON; `None` удаляет строку.
fn put_setting<T: Serialize>(
    connection: &Connection,
    key: &str,
    value: Option<&T>,
) -> Result<(), String> {
    let Some(value) = value else {
        connection
            .execute("DELETE FROM app_settings WHERE key = ?1", [key])
            .map_err(write_error)?;
        return Ok(());
    };
    let value = serde_json::to_string(value).map_err(|error| error.to_string())?;
    connection
        .execute(
            "INSERT INTO app_settings(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, &value],
        )
        .map_err(write_error)?;
    Ok(())
}

/// Имена разделов и групп придумывает интерфейс; здесь проверяется только их
/// форма, чтобы в базу не попал произвольный текст.
fn require_identifier(value: &str) -> Result<(), String> {
    let valid = (1..=40).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'-');
    if valid {
        Ok(())
    } else {
        Err("Unexpected section name".to_string())
    }
}

/// Ошибка чтения состояния для разработчика и окна сообщения.
fn read_error(error: rusqlite::Error) -> String {
    format!("Could not read the workspace: {error}")
}

/// Ошибка записи состояния для разработчика и окна сообщения.
fn write_error(error: rusqlite::Error) -> String {
    format!("Could not save the workspace: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Language, Theme};
    use crate::storage::tests::{draft, TempStore};

    /// Вкладка для сервера на разделе.
    fn tab(server_id: &str, section: &str) -> WorkspaceTab {
        WorkspaceTab {
            server_id: server_id.to_string(),
            section: section.to_string(),
        }
    }

    /// Хранилище с тремя серверами и их идентификаторы.
    fn three_servers() -> (TempStore, Vec<String>) {
        let temp = TempStore::new();
        let ids = ["alpha", "beta", "gamma"]
            .map(|name| crate::storage::tests::save(&temp.store, &draft(name)).id)
            .to_vec();
        (temp, ids)
    }

    /// Вкладки, порядок, разделы и активная вкладка переживают перезапуск.
    #[test]
    fn tabs_survive_a_restart() {
        let (temp, ids) = three_servers();
        let state = WorkspaceState {
            tabs: vec![
                tab(&ids[2], "overview"),
                tab(&ids[0], "files"),
                tab(&ids[1], "ssh-keys"),
            ],
            active_server_id: Some(ids[0].clone()),
        };
        save(&temp.store, &state).unwrap();
        assert_eq!(load(&temp.reopen()).unwrap(), state);
    }

    /// Вкладка удалённого сервера исчезает, даже если интерфейс прислал её позже.
    #[test]
    fn a_deleted_server_loses_its_tab() {
        let (temp, ids) = three_servers();
        let state = WorkspaceState {
            tabs: ids.iter().map(|id| tab(id, "files")).collect(),
            active_server_id: Some(ids[1].clone()),
        };
        save(&temp.store, &state).unwrap();
        crate::servers::delete(&temp.store, &ids[1]).unwrap();
        let expected = WorkspaceState {
            tabs: vec![tab(&ids[0], "files"), tab(&ids[2], "files")],
            active_server_id: None,
        };
        assert_eq!(load(&temp.store).unwrap(), expected);
        save(&temp.store, &state).unwrap();
        assert_eq!(load(&temp.store).unwrap(), expected);
    }

    /// Вторая вкладка того же сервера не сохраняется, первая остаётся.
    #[test]
    fn a_server_keeps_one_tab() {
        let (temp, ids) = three_servers();
        let state = WorkspaceState {
            tabs: vec![tab(&ids[0], "files"), tab(&ids[0], "logs")],
            active_server_id: None,
        };
        save(&temp.store, &state).unwrap();
        assert_eq!(load(&temp.store).unwrap().tabs, [tab(&ids[0], "files")]);
    }

    /// Имя раздела не может быть произвольным текстом; прежнее состояние цело.
    #[test]
    fn free_text_is_refused() {
        let (temp, ids) = three_servers();
        let good = WorkspaceState {
            tabs: vec![tab(&ids[0], "files")],
            active_server_id: None,
        };
        save(&temp.store, &good).unwrap();
        for section in ["", "Files", "pass word", "раздел", &"a".repeat(41)] {
            let bad = WorkspaceState {
                tabs: vec![tab(&ids[0], section)],
                active_server_id: None,
            };
            assert!(save(&temp.store, &bad).is_err(), "{section:?}");
        }
        assert_eq!(load(&temp.store).unwrap(), good);
    }

    /// Настройки сохраняются, стираются и не читаются, если записаны не этой версией.
    #[test]
    fn settings_are_kept_and_cleared() {
        let temp = TempStore::new();
        assert_eq!(
            load_settings(&temp.store).unwrap(),
            AppSettings::default(),
            "a new database has no settings"
        );
        let settings = AppSettings {
            language: Some(Language::Ru),
            theme: Some(Theme::System),
            scale: Some(120),
            sidebar_collapsed: Some(true),
            expanded_groups: Some(vec!["system".to_string()]),
            dock_height: Some(320),
        };
        save_settings(&temp.store, &settings).unwrap();
        assert_eq!(load_settings(&temp.reopen()).unwrap(), settings);

        temp.store
            .connection()
            .unwrap()
            .execute_batch(
                "UPDATE app_settings SET value = '\"sepia\"' WHERE key = 'theme';
                 UPDATE app_settings SET value = '7000' WHERE key = 'scale';",
            )
            .unwrap();
        let read = load_settings(&temp.store).unwrap();
        assert_eq!((read.theme, read.scale), (None, None));
        assert_eq!(read.language, Some(Language::Ru));

        save_settings(&temp.store, &AppSettings::default()).unwrap();
        assert_eq!(load_settings(&temp.store).unwrap(), AppSettings::default());
    }

    /// Масштаб и высота панели вне диапазона не сохраняются.
    #[test]
    fn unusable_sizes_are_refused() {
        let temp = TempStore::new();
        for settings in [
            AppSettings {
                scale: Some(1000),
                ..AppSettings::default()
            },
            AppSettings {
                dock_height: Some(3),
                ..AppSettings::default()
            },
        ] {
            assert!(save_settings(&temp.store, &settings).is_err());
        }
    }
}
