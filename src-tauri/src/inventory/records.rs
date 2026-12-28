//! Опись в базе приложения: последнее прочитанное и последняя неудача каждой
//! части.
//!
//! Часть заменяется целиком. Сведения остаются, пока сервер на прежнем адресе: за
//! новым может быть другая машина. Вместе с сервером строки удаляет сама база.

use crate::inventory::{
    InventoryContent, InventoryFailure, InventoryGap, InventoryPart, InventoryRecord,
};
use crate::models::SummaryAddress;
use crate::storage::Store;
use crate::AppError;
use rusqlite::{params, Connection, OptionalExtension, Row};

/// Итог чтения одной части.
pub(super) enum Reading {
    /// Прочитана; `complete` — уместилось и открылось всё.
    Read {
        content: InventoryContent,
        complete: bool,
    },
    Unread(InventoryGap, String),
}

/// Столбцы записи в том порядке, в котором их читает [`from_row`].
const COLUMNS: &str =
    "server_id, part, read_at, as_root, complete, content, failed_at, gap, detail";

/// Сколько промежуточных серверов проходит [`route`].
const ROUTE_LIMIT: usize = 32;

/// Запись из строки базы. Содержимое, которого эта версия не понимает, не
/// показывается: часть прочитается заново.
fn from_row(row: &Row<'_>) -> rusqlite::Result<Option<InventoryRecord>> {
    let Some(part) = word_to::<InventoryPart>(&row.get::<_, String>(1)?) else {
        return Ok(None);
    };
    let content = row
        .get::<_, Option<String>>(5)?
        .and_then(|text| serde_json::from_str::<InventoryContent>(&text).ok())
        .filter(|content| content.part() == part);
    let gap = row.get::<_, Option<String>>(7)?;
    Ok(Some(InventoryRecord {
        server_id: row.get(0)?,
        part,
        read_at: row.get::<_, Option<i64>>(2)?.filter(|_| content.is_some()),
        as_root: row.get(3)?,
        complete: row.get(4)?,
        content,
        failure: row
            .get::<_, Option<i64>>(6)?
            .zip(gap.and_then(|word| word_to(&word)))
            .map(|(at, gap)| -> rusqlite::Result<_> {
                Ok(InventoryFailure {
                    at,
                    gap,
                    detail: row.get(8)?,
                })
            })
            .transpose()?,
    }))
}

/// Код из слова базы; `None` — эта версия его не знает.
fn word_to<T: serde::de::DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(word.to_string())).ok()
}

/// Слово для базы: то же, под которым код знает интерфейс.
fn word_of(code: impl serde::Serialize) -> Result<String, AppError> {
    match serde_json::to_value(code) {
        Ok(serde_json::Value::String(word)) => Ok(word),
        _ => Err("Could not name a part of the inventory".into()),
    }
}

/// Почему опись не прочитана из базы или не записана.
fn broken(error: rusqlite::Error) -> String {
    format!("Could not use the saved inventory: {error}")
}

/// Опись всех серверов, у которых она есть.
pub(crate) fn list(store: &Store) -> Result<Vec<InventoryRecord>, AppError> {
    let connection = store.connection()?;
    let mut statement = connection
        .prepare(&format!(
            "SELECT {COLUMNS} FROM server_inventory ORDER BY server_id, part"
        ))
        .map_err(broken)?;
    let rows = statement
        .query_map([], from_row)
        .and_then(|rows| rows.filter_map(Result::transpose).collect())
        .map_err(broken);
    rows.map_err(AppError::from)
}

/// Путь к серверу: его адрес и адреса промежуточных серверов по порядку. Сменился
/// любой из них — за тем же сервером в списке может быть другая машина. Пусто, если
/// сервера нет.
pub(super) fn route(
    connection: &Connection,
    server_id: &str,
) -> Result<Vec<SummaryAddress>, AppError> {
    let mut route: Vec<SummaryAddress> = Vec::new();
    let mut next = Some(server_id.to_string());
    // Кольцо из промежуточных серверов не сохраняется, но и не должно нас завесить.
    while let Some(id) = next.take().filter(|_| route.len() < ROUTE_LIMIT) {
        let step = connection
            .query_row(
                "SELECT host, port, jump_host_id FROM servers WHERE id = ?1",
                [id],
                |row| {
                    Ok(SummaryAddress {
                        host: row.get(0)?,
                        port: row.get(1)?,
                        jump_host_id: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(broken)?;
        if let Some(step) = step {
            next.clone_from(&step.jump_host_id);
            route.push(step);
        }
    }
    Ok(route)
}

/// Дополняет новый список портов тем, что в прошлый раз назвал root: без него
/// программы не видно, а порт тот же. Службу `ss` называет и без root: если она
/// теперь другая, то и программа другая. У такой программы своё время.
fn keep_programs(content: &mut InventoryContent, before: &InventoryRecord) {
    let (InventoryContent::Ports { items }, Some(InventoryContent::Ports { items: known })) =
        (content, &before.content)
    else {
        return;
    };
    for port in items.iter_mut().filter(|port| port.program.is_none()) {
        let same = known.iter().find(|old| {
            (old.port, old.protocol, &old.address) == (port.port, port.protocol, &port.address)
                && old.program.is_some()
                && (port.unit.is_none() || port.unit == old.unit)
                && (port.engine.is_none() || port.engine == old.engine)
        });
        if let Some(old) = same {
            port.program.clone_from(&old.program);
            port.unit.clone_from(&old.unit);
            port.engine = old.engine;
            port.program_read_at = old.program_read_at.or(before.read_at);
        }
    }
}

/// Записывает итог чтения и возвращает запись, какой она стала. `None` — сервера
/// нет или путь к нему уже не `from`: чтение началось раньше, чем адрес сменили.
///
/// Неудача прежних сведений не трогает. Прочитанное от root не заменяется тем,
/// что без root открылось не всё.
pub(super) fn save(
    store: &Store,
    server_id: &str,
    from: &[SummaryAddress],
    part: InventoryPart,
    as_root: bool,
    reading: Reading,
    now: i64,
) -> Result<Option<InventoryRecord>, AppError> {
    let mut connection = store.connection()?;
    let transaction = connection.transaction().map_err(broken)?;
    if from.is_empty() || route(&transaction, server_id)? != from {
        return Ok(None);
    }
    let word = word_of(part)?;
    let before = transaction
        .query_row(
            &format!("SELECT {COLUMNS} FROM server_inventory WHERE server_id = ?1 AND part = ?2"),
            [server_id, &word],
            from_row,
        )
        .optional()
        .map_err(broken)?
        .flatten()
        .unwrap_or(InventoryRecord {
            server_id: server_id.to_string(),
            part,
            read_at: None,
            as_root: false,
            complete: true,
            content: None,
            failure: None,
        });
    let failed = |before: InventoryRecord, gap, detail| InventoryRecord {
        failure: Some(InventoryFailure {
            at: now,
            gap,
            detail,
        }),
        ..before
    };
    let next = match reading {
        Reading::Unread(gap, detail) => failed(before, gap, detail),
        Reading::Read { content, .. }
            if !as_root
                && before.as_root
                && matches!(&content, InventoryContent::Sites { unread_files, .. } if *unread_files > 0) =>
        {
            failed(before, InventoryGap::NeedsRoot, String::new())
        }
        Reading::Read {
            mut content,
            complete,
        } => {
            if !as_root {
                keep_programs(&mut content, &before);
            }
            InventoryRecord {
                read_at: Some(now),
                as_root,
                complete,
                content: Some(content),
                failure: None,
                ..before
            }
        }
    };
    let content = next
        .content
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|error| format!("Could not save the inventory: {error}"))?;
    let failure = next.failure.as_ref();
    transaction
        .execute(
            &format!(
                "INSERT OR REPLACE INTO server_inventory ({COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
            ),
            params![
                next.server_id,
                word,
                next.read_at,
                next.as_root,
                next.complete,
                content,
                failure.map(|failure| failure.at),
                failure.map(|failure| word_of(failure.gap)).transpose()?,
                failure.map_or("", |failure| &failure.detail),
            ],
        )
        .map_err(broken)?;
    transaction.commit().map_err(broken)?;
    Ok(Some(next))
}

/// Забывает опись этих серверов. Вызывается в транзакции, которая меняет адрес.
pub(crate) fn forget(connection: &Connection, server_ids: &[String]) -> rusqlite::Result<()> {
    let mut statement = connection.prepare("DELETE FROM server_inventory WHERE server_id = ?1")?;
    for id in server_ids {
        statement.execute([id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{InventoryPort, InventorySite, WebServer};
    use crate::models::ServerProfile;
    use crate::socket_items::SocketProtocol;
    use crate::storage::tests::{draft, save as save_server, TempStore};

    /// Прочитанная целиком система с этим названием.
    fn system(distro: &str) -> Reading {
        Reading::Read {
            content: InventoryContent::System {
                distro: Some(distro.to_string()),
                architecture: None,
            },
            complete: true,
        }
    }

    /// Сайты: одно имя и число непрочитанных файлов.
    fn sites(name: &str, unread_files: u32) -> Reading {
        Reading::Read {
            content: InventoryContent::Sites {
                items: vec![InventorySite {
                    name: name.to_string(),
                    server: WebServer::Nginx,
                }],
                servers: vec![WebServer::Nginx],
                unread_files,
            },
            complete: unread_files == 0,
        }
    }

    /// Порт 5432 с этой программой.
    fn ports(program: Option<&str>) -> Reading {
        Reading::Read {
            content: InventoryContent::Ports {
                items: vec![InventoryPort {
                    port: 5432,
                    protocol: SocketProtocol::Tcp,
                    address: "127.0.0.1".to_string(),
                    program: program.map(str::to_string),
                    unit: None,
                    engine: None,
                    program_read_at: None,
                }],
            },
            complete: true,
        }
    }

    /// Нынешний путь к серверу.
    fn route_of(store: &Store, id: &str) -> Vec<SummaryAddress> {
        route(&store.connection().unwrap(), id).unwrap()
    }

    /// Записывает итог чтения по нынешнему адресу сервера.
    fn put(
        store: &Store,
        server: &ServerProfile,
        part: InventoryPart,
        as_root: bool,
        reading: Reading,
        now: i64,
    ) -> InventoryRecord {
        save(
            store,
            &server.id,
            &route_of(store, &server.id),
            part,
            as_root,
            reading,
            now,
        )
        .unwrap()
        .unwrap()
    }

    /// Прочитанное переживает перезапуск, а неудача оставляет его с прежним
    /// временем и называет причину. Удача причину убирает.
    #[test]
    fn a_failure_keeps_what_was_known() {
        let temp = TempStore::new();
        let server = save_server(&temp.store, &draft("alpha"));
        let part = InventoryPart::System;
        put(&temp.store, &server, part, false, system("Debian"), 1);
        let failed = put(
            &temp.store,
            &server,
            part,
            false,
            Reading::Unread(InventoryGap::Failed, "no answer".to_string()),
            2,
        );
        assert_eq!(failed.read_at, Some(1));
        assert!(failed.content.is_some());
        let failure = failed.failure.as_ref().unwrap();
        assert_eq!((failure.at, failure.gap), (2, InventoryGap::Failed));
        let store = temp.reopen();
        assert_eq!(list(&store).unwrap(), [failed]);
        let read = put(&store, &server, part, false, system("Alpine"), 3);
        assert_eq!((read.read_at, read.failure), (Some(3), None));
    }

    /// Часть, которую ни разу не прочитали, известна только своей неудачей.
    #[test]
    fn a_part_never_read_has_no_content() {
        let temp = TempStore::new();
        let server = save_server(&temp.store, &draft("alpha"));
        let record = put(
            &temp.store,
            &server,
            InventoryPart::Containers,
            false,
            Reading::Unread(InventoryGap::NeedsRoot, String::new()),
            5,
        );
        assert_eq!((record.read_at, &record.content), (None, &None));
        assert_eq!(list(&temp.store).unwrap(), [record]);
    }

    /// То, что прочитал root, не стирает чтение, которому открылось не всё; полное
    /// чтение и новое чтение от root заменяют его.
    #[test]
    fn a_partial_reading_does_not_replace_the_one_of_root() {
        let temp = TempStore::new();
        let server = save_server(&temp.store, &draft("alpha"));
        let part = InventoryPart::Sites;
        put(
            &temp.store,
            &server,
            part,
            true,
            sites("closed.example", 0),
            1,
        );
        let kept = put(
            &temp.store,
            &server,
            part,
            false,
            sites("open.example", 1),
            2,
        );
        assert_eq!(
            (kept.read_at, kept.as_root, kept.complete),
            (Some(1), true, true)
        );
        assert_eq!(kept.failure.unwrap().gap, InventoryGap::NeedsRoot);
        let whole = put(
            &temp.store,
            &server,
            part,
            false,
            sites("open.example", 0),
            3,
        );
        assert_eq!((whole.read_at, whole.as_root), (Some(3), false));
    }

    /// Программа порта, которую назвал root, остаётся со своим временем, пока её
    /// не назовут снова.
    #[test]
    fn a_program_named_by_root_keeps_its_time() {
        let temp = TempStore::new();
        let server = save_server(&temp.store, &draft("alpha"));
        let part = InventoryPart::Ports;
        let of = |record: InventoryRecord| match record.content {
            Some(InventoryContent::Ports { mut items }) => {
                let port = items.remove(0);
                (port.program, port.program_read_at)
            }
            other => panic!("{other:?}"),
        };
        let named = Some("postgres".to_string());
        put(&temp.store, &server, part, true, ports(Some("postgres")), 1);
        for now in [2, 3] {
            let record = put(&temp.store, &server, part, false, ports(None), now);
            assert_eq!(record.read_at, Some(now));
            assert_eq!(of(record), (named.clone(), Some(1)));
        }
        let gone = put(&temp.store, &server, part, true, ports(None), 4);
        assert_eq!(of(gone), (None, None));
    }

    /// Служба, которую видно и без root, не мешает помнить программу; у другой
    /// службы на том же порту программа уже другая.
    #[test]
    fn a_program_is_kept_beside_its_unit() {
        let temp = TempStore::new();
        let server = save_server(&temp.store, &draft("alpha"));
        let part = InventoryPart::Ports;
        let of_unit = |program: Option<&str>, unit: Option<&str>| {
            let mut reading = ports(program);
            if let Reading::Read {
                content: InventoryContent::Ports { items },
                ..
            } = &mut reading
            {
                items[0].unit = unit.map(str::to_string);
            }
            reading
        };
        let unit = Some("postgresql.service");
        for (seen, kept) in [
            (unit, (Some("postgres"), unit)),
            (None, (Some("postgres"), unit)),
            (Some("other.service"), (None, Some("other.service"))),
        ] {
            put(
                &temp.store,
                &server,
                part,
                true,
                of_unit(Some("postgres"), unit),
                1,
            );
            let record = put(&temp.store, &server, part, false, of_unit(None, seen), 2);
            let Some(InventoryContent::Ports { items }) = record.content else {
                panic!("no ports");
            };
            assert_eq!(
                (items[0].program.as_deref(), items[0].unit.as_deref()),
                kept
            );
            assert_eq!(items[0].program_read_at, kept.0.map(|_| 1));
        }
    }

    /// Опоздавшее чтение по прежнему адресу не сохраняется, а смена адреса, порта и
    /// промежуточного сервера стирает опись, но не карточку.
    #[test]
    fn the_inventory_belongs_to_the_address() {
        let temp = TempStore::new();
        let store = &temp.store;
        let mut gate = draft("gate");
        let mut inner = draft("inner");
        inner.jump_host_id = Some(gate.id.clone());
        inner.card.responsible = "Anna".to_string();
        let other = draft("other");
        for draft in [&gate, &inner, &other] {
            save_server(store, draft);
        }
        let remember_all = || {
            for server in store.list_servers().unwrap() {
                put(store, &server, InventoryPart::System, false, system("x"), 1);
            }
        };
        let left = || {
            let mut ids: Vec<_> = list(store)
                .unwrap()
                .into_iter()
                .map(|record| record.server_id)
                .collect();
            ids.sort();
            ids
        };
        remember_all();
        let late = [&gate.id, &inner.id].map(|id| (id.clone(), route_of(store, id)));
        assert_eq!(late[1].1.len(), 2, "the way goes through the gate");
        gate.is_new = false;
        gate.notes = "changed".to_string();
        crate::servers::save(store, &gate).unwrap();
        assert_eq!(left().len(), 3, "notes forget nothing");
        gate.host = "192.0.2.77".to_string();
        crate::servers::save(store, &gate).unwrap();
        assert_eq!(left(), std::slice::from_ref(&other.id));
        assert_eq!(
            store.get_server(&inner.id).unwrap().card.responsible,
            "Anna"
        );
        let part = InventoryPart::System;
        for (id, from) in &late {
            assert!(save(store, id, from, part, false, system("late"), 2)
                .unwrap()
                .is_none());
        }
        assert_eq!(left(), std::slice::from_ref(&other.id));
        remember_all();
        crate::servers::delete(store, &gate.id).unwrap();
        assert_eq!(left(), [other.id]);
    }

    /// Содержимое другой версии приложения не ломает список: часть считается
    /// непрочитанной.
    #[test]
    fn a_content_of_another_version_is_not_shown() {
        let temp = TempStore::new();
        let server = save_server(&temp.store, &draft("alpha"));
        let part = InventoryPart::System;
        put(&temp.store, &server, part, false, system("Debian"), 1);
        temp.store
            .connection()
            .unwrap()
            .execute(
                "UPDATE server_inventory SET content = '{\"part\":\"future\"}'",
                [],
            )
            .unwrap();
        let saved = list(&temp.store).unwrap();
        assert_eq!((saved[0].read_at, &saved[0].content), (None, &None));
    }
}
