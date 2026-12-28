//! Сообщения о серверах: что и когда случилось и чем закончилось.
//!
//! Составляет их интерфейс: проблемы знает только он, и список у него свой, а
//! здесь лежит копия, которая переживает перезапуск. Сообщение — запись о
//! проблеме, а не о событии: начало, конец и повторы меняют одну строку. Вместе с
//! сервером строки удаляет сама база.

use crate::models::{ProblemLevel, SummaryAddress};
use crate::problems::{MessageOutcome, ServerMessage, MAX_KEY_BYTES};
use crate::storage::Store;
use crate::AppError;
use chrono::Utc;
use rusqlite::{params, Connection, Row};

/// Сколько хранить сообщение, считая от его последнего известия, в миллисекундах.
const KEPT_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// Сколько сообщений хранить самое большее.
const KEPT_COUNT: u32 = 1000;
/// Больше факт не бывает: самое длинное в нём — путь, а он есть и в ключе.
const MAX_FACT_BYTES: usize = 2 * MAX_KEY_BYTES;
/// Длина номера, который даёт сообщению интерфейс.
const MAX_ID_BYTES: usize = 64;

/// Все сохранённые сообщения, новые впереди. Строка, которой эта версия не
/// понимает, пропущена.
pub(crate) fn list(store: &Store) -> Result<Vec<ServerMessage>, AppError> {
    let connection = store.connection()?;
    prune(&connection, Utc::now().timestamp_millis()).map_err(not_saved)?;
    let mut statement = connection
        .prepare("SELECT * FROM server_messages ORDER BY raised_at DESC, id")
        .map_err(not_read)?;
    let rows = statement
        .query_map([], from_row)
        .and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>)
        .map_err(not_read)?;
    Ok(rows.into_iter().flatten().collect())
}

/// Читает строку; `None` — уровень, исход или факт записала другая версия.
fn from_row(row: &Row) -> rusqlite::Result<Option<ServerMessage>> {
    let level = ProblemLevel::parse(&row.get::<_, String>("level")?);
    let outcome = MessageOutcome::parse(&row.get::<_, String>("outcome")?);
    let fact = serde_json::from_str(&row.get::<_, String>("fact")?).ok();
    let (Some(level), Some(outcome), Some(fact)) = (level, outcome, fact) else {
        return Ok(None);
    };
    Ok(Some(ServerMessage {
        id: row.get("id")?,
        server_id: row.get("server_id")?,
        topic: row.get("topic")?,
        level,
        fact,
        started_at: row.get("started_at")?,
        raised_at: row.get("raised_at")?,
        checked_at: row.get("checked_at")?,
        ended_at: row.get("ended_at")?,
        outcome,
        times: row.get("times")?,
        seen: row.get("seen")?,
    }))
}

/// Записывает новое сообщение и удаляет лишние. Повтор с тем же номером второго
/// не создаёт. Ничего не делает, если сервера нет или он уже на другом адресе:
/// сообщение могло относиться к другой машине. Без сервера сообщение общее, и
/// адреса у него нет.
pub(crate) fn add(
    store: &Store,
    message: &ServerMessage,
    address: Option<&SummaryAddress>,
) -> Result<(), AppError> {
    let fact = fact_of(message)?;
    let connection = store.connection()?;
    connection
        .execute(
            "INSERT OR REPLACE INTO server_messages
                (id, server_id, topic, level, fact, started_at, raised_at, checked_at, ended_at,
                 outcome, times, seen)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12
             WHERE ?2 IS NULL OR EXISTS (
                SELECT 1 FROM servers
                WHERE id = ?2 AND host = ?13 AND port = ?14 AND jump_host_id IS ?15)",
            params![
                message.id,
                message.server_id,
                message.topic,
                message.level.word(),
                fact,
                message.started_at,
                message.raised_at,
                message.checked_at,
                message.ended_at,
                message.outcome.word(),
                message.times,
                message.seen,
                address.map(|address| &address.host),
                address.map(|address| address.port),
                address.and_then(|address| address.jump_host_id.as_ref()),
            ],
        )
        .and_then(|_| prune(&connection, Utc::now().timestamp_millis()))
        .map_err(|error| not_saved(error).into())
}

/// Меняет записанное сообщение. Стёртое — вместе с сервером, его прежним адресом
/// или самим пользователем — не возвращается.
pub(crate) fn change(store: &Store, message: &ServerMessage) -> Result<(), AppError> {
    let fact = fact_of(message)?;
    store
        .connection()?
        .execute(
            "UPDATE server_messages
             SET level = ?2, fact = ?3, checked_at = ?4, ended_at = ?5, outcome = ?6, times = ?7,
                 seen = ?8, raised_at = ?9
             WHERE id = ?1",
            params![
                message.id,
                message.level.word(),
                fact,
                message.checked_at,
                message.ended_at,
                message.outcome.word(),
                message.times,
                message.seen,
                message.raised_at,
            ],
        )
        .map(|_| ())
        .map_err(|error| not_saved(error).into())
}

/// Удаляет все сообщения.
pub(crate) fn clear(store: &Store) -> Result<(), AppError> {
    store
        .connection()?
        .execute("DELETE FROM server_messages", [])
        .map(|_| ())
        .map_err(|error| not_saved(error).into())
}

/// Забывает сообщения этих серверов. Вызывается в транзакции, которая меняет адрес.
pub(crate) fn forget(connection: &Connection, server_ids: &[String]) -> rusqlite::Result<()> {
    let mut statement = connection.prepare("DELETE FROM server_messages WHERE server_id = ?1")?;
    for id in server_ids {
        statement.execute([id])?;
    }
    Ok(())
}

/// Удаляет старые сообщения и те, что не помещаются. Проблема, которая длится
/// дольше месяца, остаётся: известие о ней свежее.
fn prune(connection: &Connection, now: i64) -> rusqlite::Result<()> {
    connection.execute(
        "DELETE FROM server_messages
         WHERE MAX(checked_at, COALESCE(ended_at, 0)) < ?1
            OR id NOT IN (
                SELECT id FROM server_messages ORDER BY raised_at DESC, id LIMIT ?2)",
        params![now - KEPT_MS, KEPT_COUNT],
    )?;
    Ok(())
}

/// Факт текстом; ошибка, если поля сообщения не могли появиться сами.
fn fact_of(message: &ServerMessage) -> Result<String, AppError> {
    let fact = message.fact.to_string();
    let sound = |text: &str, limit: usize| !text.is_empty() && text.len() <= limit;
    if !sound(&message.id, MAX_ID_BYTES)
        || !sound(&message.topic, MAX_KEY_BYTES)
        || !sound(&fact, MAX_FACT_BYTES)
    {
        return Err("Invalid server message".into());
    }
    Ok(fact)
}

/// Почему сообщения не прочитаны.
fn not_read(error: rusqlite::Error) -> String {
    format!("Could not read the server messages: {error}")
}

/// Почему сообщение не записано.
fn not_saved(error: rusqlite::Error) -> String {
    format!("Could not save the server messages: {error}")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::models::ServerProfile;
    use crate::storage::tests::{draft, save, TempStore};
    use serde_json::json;

    /// Сообщение об упавшей службе, которая случилась столько миллисекунд назад.
    fn message(id: &str, server: Option<&ServerProfile>, ago: i64) -> ServerMessage {
        let at = Utc::now().timestamp_millis() - ago;
        ServerMessage {
            id: id.to_string(),
            server_id: server.map(|server| server.id.clone()),
            topic: "service:nginx.service".to_string(),
            level: ProblemLevel::Critical,
            fact: json!({ "kind": "service", "name": "nginx.service" }),
            started_at: at,
            raised_at: at,
            checked_at: at,
            ended_at: None,
            outcome: MessageOutcome::Going,
            times: 1,
            seen: false,
        }
    }

    /// Записывает сообщение этого сервера с его нынешним адресом.
    pub(crate) fn remember(store: &Store, server: &ServerProfile) {
        let address = SummaryAddress::from(server);
        add(store, &message(&server.id, Some(server), 0), Some(&address)).unwrap();
    }

    /// Серверы, у которых есть сообщения, по порядку номеров.
    pub(crate) fn remembered(store: &Store) -> Vec<String> {
        let messages = list(store).unwrap().into_iter();
        let mut ids: Vec<_> = messages.filter_map(|message| message.server_id).collect();
        ids.sort();
        ids
    }

    /// Номера сохранённых сообщений.
    fn ids(store: &Store) -> Vec<String> {
        let messages = list(store).unwrap();
        messages.into_iter().map(|message| message.id).collect()
    }

    /// Сообщение переживает перезапуск целиком, повтор не создаёт второго, а
    /// изменение меняет то же самое.
    #[test]
    fn a_message_survives_a_restart() {
        let temp = TempStore::new();
        let server = save(&temp.store, &draft("alpha"));
        let address = SummaryAddress::from(&server);
        let mut first = message("m1", Some(&server), 5000);
        add(&temp.store, &first, Some(&address)).unwrap();
        add(&temp.store, &first, Some(&address)).unwrap();
        add(&temp.store, &message("m2", None, 1000), None).unwrap();
        assert_eq!(ids(&temp.store), ["m2", "m1"]);

        first.ended_at = Some(first.started_at + 60);
        first.outcome = MessageOutcome::EndedUnseen;
        first.times = 4;
        first.seen = true;
        change(&temp.store, &first).unwrap();
        assert_eq!(list(&temp.reopen()).unwrap()[1], first);
        clear(&temp.store).unwrap();
        // Стёртое изменением не возвращается.
        change(&temp.store, &first).unwrap();
        assert!(ids(&temp.store).is_empty());
    }

    /// Хранится месяц и не больше тысячи. Проблема, которая началась давно, но о
    /// которой известно до сих пор, остаётся.
    #[test]
    fn old_messages_go_away() {
        let temp = TempStore::new();
        let store = &temp.store;
        add(store, &message("old", None, KEPT_MS + 60_000), None).unwrap();
        let mut long = message("long", None, KEPT_MS + 60_000);
        long.checked_at = Utc::now().timestamp_millis();
        add(store, &long, None).unwrap();
        assert_eq!(ids(store), ["long"]);
        clear(store).unwrap();

        for index in 0..KEPT_COUNT + 2 {
            let ago = i64::from(KEPT_COUNT + 2 - index) * 1000;
            add(store, &message(&format!("m{index}"), None, ago), None).unwrap();
        }
        let left = ids(store);
        assert_eq!(left.len(), 1000);
        assert_eq!(left.last().unwrap(), "m2");
    }

    /// Сообщение, которое опоздало со сменой адреса, и сообщение удалённого
    /// сервера не записываются.
    #[test]
    fn a_message_belongs_to_the_address_it_came_from() {
        let temp = TempStore::new();
        let server = save(&temp.store, &draft("alpha"));
        let mut address = SummaryAddress::from(&server);
        let late = message("late", Some(&server), 0);
        address.port += 1;
        add(&temp.store, &late, Some(&address)).unwrap();
        add(&temp.store, &late, None).unwrap();
        assert!(ids(&temp.store).is_empty());

        address.port -= 1;
        add(&temp.store, &late, Some(&address)).unwrap();
        assert_eq!(ids(&temp.store), ["late"]);
        crate::servers::delete(&temp.store, &server.id).unwrap();
        assert!(ids(&temp.store).is_empty());
    }

    /// Строка другой версии не мешает прочитать остальные, а негодное сообщение
    /// не записывается.
    #[test]
    fn a_strange_message_is_skipped() {
        let temp = TempStore::new();
        for id in ["good", "bad"] {
            add(&temp.store, &message(id, None, 0), None).unwrap();
        }
        temp.second_connection()
            .execute(
                "UPDATE server_messages SET outcome = 'later' WHERE id = 'bad'",
                [],
            )
            .unwrap();
        assert_eq!(ids(&temp.store), ["good"]);

        let mut huge = message("huge", None, 0);
        huge.fact = json!({ "kind": "disk", "mount": "x".repeat(MAX_FACT_BYTES) });
        assert!(add(&temp.store, &huge, None).is_err());
        assert!(add(&temp.store, &message("", None, 0), None).is_err());
    }
}
