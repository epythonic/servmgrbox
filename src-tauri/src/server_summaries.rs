//! Последнее известное о состоянии серверов: его видно в списке, пока сервер не
//! подключён.
//!
//! Сводку составляет интерфейс: проблемы знает только он. Здесь она лежит, пока
//! сервер на прежнем адресе: за новым может быть другая машина. Вместе с сервером
//! строку удаляет сама база.

use crate::models::{ProblemLevel, SummaryAddress};
use crate::storage::Store;
use crate::AppError;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

/// Самый заполненный диск в сводке сервера.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryDisk {
    pub mount: String,
    pub percent: f64,
}

/// Последнее известное о состоянии сервера. `None` — сервер этого не сообщил.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSummary {
    /// Когда получено, в миллисекундах по часам приложения.
    pub read_at: i64,
    pub memory_percent: Option<f64>,
    pub disk: Option<SummaryDisk>,
    /// Средняя нагрузка за пять минут.
    pub load: Option<f64>,
    pub cores: Option<u32>,
    /// Сколько проблем было показано; сведения и скрытое не считаются.
    pub problems: u32,
    /// Уровень самой тяжёлой из них; `None` — проблем не было.
    pub level: Option<ProblemLevel>,
}

/// Сводка и сервер, которому она принадлежит.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSummary {
    pub server_id: String,
    pub summary: ServerSummary,
}

/// Сводки всех серверов, у которых они есть.
pub(crate) fn list(store: &Store) -> Result<Vec<SavedSummary>, AppError> {
    let connection = store.connection()?;
    let mut statement = connection
        .prepare(
            "SELECT server_id, read_at, memory_percent, disk_mount, disk_percent, load, cores,
                    problems, level
             FROM server_summaries ORDER BY server_id",
        )
        .map_err(not_read)?;
    let rows = statement
        .query_map([], |row| {
            let disk = match (row.get(3)?, row.get(4)?) {
                (Some(mount), Some(percent)) => Some(SummaryDisk { mount, percent }),
                _ => None,
            };
            Ok(SavedSummary {
                server_id: row.get(0)?,
                summary: ServerSummary {
                    read_at: row.get(1)?,
                    memory_percent: row.get(2)?,
                    disk,
                    load: row.get(5)?,
                    cores: row.get(6)?,
                    problems: row.get(7)?,
                    level: row
                        .get::<_, Option<String>>(8)?
                        .and_then(|word| ProblemLevel::parse(&word)),
                },
            })
        })
        .and_then(Iterator::collect)
        .map_err(not_read);
    rows.map_err(AppError::from)
}

/// Почему сводки не прочитаны.
fn not_read(error: rusqlite::Error) -> String {
    format!("Could not read the server summaries: {error}")
}

/// Заменяет сводку сервера. Ничего не делает, если сервера нет или он уже на
/// другом адресе: чтение началось раньше, чем адрес сменили.
pub(crate) fn save(
    store: &Store,
    server_id: &str,
    address: &SummaryAddress,
    summary: &ServerSummary,
) -> Result<(), AppError> {
    store
        .connection()?
        .execute(
            "INSERT OR REPLACE INTO server_summaries
                (server_id, read_at, memory_percent, disk_mount, disk_percent, load, cores,
                 problems, level)
             SELECT id, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12 FROM servers
             WHERE id = ?1 AND host = ?2 AND port = ?3 AND jump_host_id IS ?4",
            params![
                server_id,
                address.host,
                address.port,
                address.jump_host_id,
                summary.read_at,
                summary.memory_percent,
                summary.disk.as_ref().map(|disk| &disk.mount),
                summary.disk.as_ref().map(|disk| disk.percent),
                summary.load,
                summary.cores,
                summary.problems,
                summary.level.map(ProblemLevel::word),
            ],
        )
        .map(|_| ())
        .map_err(|error| format!("Could not save the server summary: {error}").into())
}

/// Забывает сводки этих серверов. Вызывается в транзакции, которая меняет адрес.
pub(crate) fn forget(connection: &Connection, server_ids: &[String]) -> rusqlite::Result<()> {
    let mut statement = connection.prepare("DELETE FROM server_summaries WHERE server_id = ?1")?;
    for id in server_ids {
        statement.execute([id])?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::models::ServerProfile;
    use crate::storage::tests::{draft, save as save_server, TempStore};

    /// Сводка с этим временем.
    fn summary(read_at: i64) -> ServerSummary {
        ServerSummary {
            read_at,
            memory_percent: Some(37.5),
            disk: Some(SummaryDisk {
                mount: "/var".to_string(),
                percent: 78.0,
            }),
            load: Some(0.5),
            cores: Some(4),
            problems: 2,
            level: Some(ProblemLevel::Critical),
        }
    }

    /// Записывает серверу сводку с его нынешним адресом.
    pub(crate) fn remember(store: &Store, server: &ServerProfile) {
        save(store, &server.id, &server.into(), &summary(1)).unwrap();
    }

    /// Серверы, у которых есть сводка.
    pub(crate) fn remembered(store: &Store) -> Vec<String> {
        let mut ids: Vec<_> = list(store)
            .unwrap()
            .into_iter()
            .map(|saved| saved.server_id)
            .collect();
        ids.sort();
        ids
    }

    /// Сводка переживает перезапуск, новая заменяет прежнюю, неизвестное остаётся
    /// неизвестным, а не нулём.
    #[test]
    fn the_last_summary_survives_a_restart() {
        let temp = TempStore::new();
        let server = save_server(&temp.store, &draft("alpha"));
        remember(&temp.store, &server);
        assert_eq!(list(&temp.store).unwrap()[0].summary, summary(1));
        let unknown = ServerSummary {
            memory_percent: None,
            disk: None,
            load: None,
            cores: None,
            problems: 0,
            level: None,
            ..summary(2)
        };
        save(&temp.store, &server.id, &(&server).into(), &unknown).unwrap();
        let store = temp.reopen();
        assert_eq!(
            list(&store).unwrap(),
            [SavedSummary {
                server_id: server.id,
                summary: unknown
            }]
        );
    }

    /// Запись о сервере на другом адресе или о том, которого нет, не остаётся.
    #[test]
    fn a_summary_of_another_address_is_not_saved() {
        let temp = TempStore::new();
        let gate = save_server(&temp.store, &draft("gate"));
        let server = save_server(&temp.store, &draft("alpha"));
        let own = SummaryAddress::from(&server);
        for address in [
            SummaryAddress {
                host: "192.0.2.99".to_string(),
                ..own.clone()
            },
            SummaryAddress {
                port: 2222,
                ..own.clone()
            },
            SummaryAddress {
                jump_host_id: Some(gate.id),
                ..own.clone()
            },
        ] {
            save(&temp.store, &server.id, &address, &summary(1)).unwrap();
            assert!(list(&temp.store).unwrap().is_empty(), "{address:?}");
        }
        crate::servers::delete(&temp.store, &server.id).unwrap();
        save(&temp.store, &server.id, &own, &summary(1)).unwrap();
        assert!(list(&temp.store).unwrap().is_empty());
    }
}
