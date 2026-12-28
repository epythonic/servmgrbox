//! Неудачные визиты обхода: что показать рядом с описью и на какие серверы не
//! входить снова.
//!
//! Отметку «вход отклонён» снимает только пользователь: удачным подключением или
//! новыми данными для входа. Она лежит в базе, поэтому и перезапуск не даёт права
//! на новую серию неудач, за которую сервер закрыл бы адрес.

use crate::inventory::{VisitOutcome, VisitRecord};
use crate::models::ServerProfile;
use crate::storage::{server_list, Store};
use crate::AppError;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, PoisonError};

/// Сколько раз за этот запуск неудачи сервера становились неверны: пользователь
/// подключился или сменил данные для входа.
static RENEWALS: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Mutex::default);

/// Почему сведения о визитах не прочитаны или не записаны.
fn broken(error: rusqlite::Error) -> String {
    format!("Could not use the saved visits: {error}")
}

/// Сервер и его промежуточные по порядку, от него к этому компьютеру. Пусто, если
/// сервера нет.
pub(super) fn way<'a>(servers: &'a [ServerProfile], server_id: &str) -> Vec<&'a ServerProfile> {
    let mut way: Vec<&ServerProfile> = Vec::new();
    let mut next = Some(server_id);
    while let Some(server) = next
        .and_then(|id| servers.iter().find(|server| server.id == id))
        .filter(|server| way.iter().all(|passed| passed.id != server.id))
    {
        next = server.jump_host_id.as_deref();
        way.push(server);
    }
    way
}

/// С чем начат визит: путь к серверу и то, сколько раз на нём обновляли вход.
/// Заметки и карточка этого не меняют.
pub(super) fn stamp(way: &[&ServerProfile]) -> Vec<(String, u64)> {
    let renewals = RENEWALS.lock().unwrap_or_else(PoisonError::into_inner);
    way.iter()
        .map(|server| {
            let count = renewals.get(&server.id).copied().unwrap_or_default();
            (server.id.clone(), count)
        })
        .collect()
}

/// Серверы, которые отклонили вход при обходе.
pub(super) fn rejected(store: &Store) -> Result<HashSet<String>, AppError> {
    let connection = store.connection()?;
    let mut statement = connection
        .prepare("SELECT server_id FROM server_visits WHERE rejected")
        .map_err(broken)?;
    let ids = statement
        .query_map([], |row| row.get(0))
        .and_then(Iterator::collect)
        .map_err(broken);
    ids.map_err(AppError::from)
}

/// Последние неудачные визиты. Запись, которой эта версия не понимает, не
/// показывается, но отметка об отказе действует и в ней.
pub(crate) fn list(store: &Store) -> Result<Vec<VisitRecord>, AppError> {
    let connection = store.connection()?;
    let mut statement = connection
        .prepare("SELECT server_id, visited_at, outcome FROM server_visits ORDER BY server_id")
        .map_err(broken)?;
    let rows = statement
        .query_map([], |row| {
            let outcome = serde_json::from_str(&row.get::<_, String>(2)?).ok();
            let (server_id, at) = (row.get(0)?, row.get(1)?);
            Ok(outcome.map(|outcome| VisitRecord {
                server_id,
                at,
                outcome,
            }))
        })
        .and_then(|rows| rows.filter_map(Result::transpose).collect())
        .map_err(broken);
    rows.map_err(AppError::from)
}

/// Записывает итог визита. Удачный стирает прежнюю неудачу, но не отметку об
/// отказе: отмеченный сервер читают только по открытому соединению, и о новом входе
/// оно ничего не говорит. Если за время визита пользователь подключился сам или
/// сменил данные для входа, итог уже неверен и не пишется.
pub(super) fn remember(
    store: &Store,
    server_id: &str,
    before: &[(String, u64)],
    outcome: &VisitOutcome,
    now: i64,
) -> Result<(), AppError> {
    let mut connection = store.connection()?;
    let transaction = connection.transaction().map_err(broken)?;
    let servers = server_list(&transaction)?;
    if stamp(&way(&servers, server_id)) != before {
        return Ok(());
    }
    let write = |id: &str, outcome: &VisitOutcome, rejected: bool| -> Result<(), AppError> {
        let text = serde_json::to_string(outcome)
            .map_err(|error| format!("Could not save the visit: {error}"))?;
        transaction
            .execute(
                "INSERT OR REPLACE INTO server_visits (server_id, visited_at, outcome, rejected)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, now, text, rejected],
            )
            .map(|_| ())
            .map_err(broken)
            .map_err(AppError::from)
    };
    let rejected_before: bool = transaction
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM server_visits WHERE server_id = ?1 AND rejected)",
            [server_id],
            |row| row.get(0),
        )
        .map_err(broken)?;
    match outcome {
        VisitOutcome::Read { .. } => {
            transaction
                .execute(
                    "DELETE FROM server_visits WHERE server_id = ?1 AND NOT rejected",
                    [server_id],
                )
                .map_err(broken)?;
        }
        // Причина уже записана, и она точнее: «сервер отклонил вход».
        _ if rejected_before => {}
        VisitOutcome::Failed { failure } if failure.server_id != server_id => {
            write(server_id, outcome, false)?;
            if failure.counted {
                let mut failure = failure.clone();
                let id = failure.server_id.clone();
                failure.target = None;
                write(&id, &VisitOutcome::Failed { failure }, true)?;
            }
        }
        VisitOutcome::Failed { failure } => write(server_id, outcome, failure.counted)?,
        _ => write(server_id, outcome, false)?,
    }
    transaction.commit().map_err(broken).map_err(AppError::from)
}

/// Пользователь сам подключился к серверу: вход на него и на промежуточные верен.
pub(crate) fn connected(store: &Store, server_id: &str) -> Result<(), AppError> {
    let connection = store.connection()?;
    let servers = server_list(&connection)?;
    let ids: Vec<_> = way(&servers, server_id)
        .into_iter()
        .map(|server| server.id.clone())
        .collect();
    forget(&connection, &ids)
        .map_err(broken)
        .map_err(AppError::from)
}

/// Забывает неудачи этих серверов: вход на них обновлён. Визит, который ещё идёт,
/// свою неудачу уже не запишет.
pub(crate) fn forget(connection: &Connection, server_ids: &[String]) -> rusqlite::Result<()> {
    let mut statement = connection.prepare("DELETE FROM server_visits WHERE server_id = ?1")?;
    let mut renewals = RENEWALS.lock().unwrap_or_else(PoisonError::into_inner);
    for id in server_ids {
        statement.execute([id])?;
        *renewals.entry(id.clone()).or_default() += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::SecretChange;
    use crate::models::{AuthMethod, ServerDraft};
    use crate::ssh::ConnectionFailure;
    use crate::storage::tests::{draft, save as save_server, TempStore};
    use serde_json::json;

    /// Неудача на сервере `on`; `counted` — он её засчитал.
    fn failed(on: &str, step: &str, counted: bool) -> VisitOutcome {
        let failure: ConnectionFailure = serde_json::from_value(json!({
            "step": step, "serverId": on, "server": on, "host": "h", "port": 22,
            "detail": "", "target": null, "message": "m", "counted": counted,
        }))
        .unwrap();
        VisitOutcome::Failed { failure }
    }

    /// Записывает итог визита к серверу в его нынешнем виде.
    fn put(store: &Store, id: &str, outcome: &VisitOutcome) {
        let servers = store.list_servers().unwrap();
        remember(store, id, &stamp(&way(&servers, id)), outcome, 1).unwrap();
    }

    /// Идентификаторы серверов с отметкой, по алфавиту.
    fn marked(store: &Store) -> Vec<String> {
        let mut ids: Vec<_> = rejected(store).unwrap().into_iter().collect();
        ids.sort();
        ids
    }

    /// Сервер `gate` и сервер `inner` за ним.
    fn behind_a_gate(temp: &TempStore) -> (ServerDraft, ServerDraft) {
        let mut gate = draft("gate");
        let mut inner = draft("inner");
        for server in [&mut gate, &mut inner] {
            server.auth_method = AuthMethod::Password;
        }
        inner.jump_host_id = Some(gate.id.clone());
        save_server(&temp.store, &gate);
        save_server(&temp.store, &inner);
        (gate, inner)
    }

    /// Отметку ставит только отказ, который засчитал сервер, и ставит её тому, кто
    /// отказал.
    #[test]
    fn only_a_counted_rejection_marks_the_server_that_rejected() {
        let temp = TempStore::new();
        let (gate, inner) = behind_a_gate(&temp);
        let both = vec![gate.id.clone(), inner.id.clone()];
        for (outcome, expected) in [
            (failed(&inner.id, "timeout", false), vec![]),
            // Способ входа не подошёл, или агент промолчал ещё до подключения.
            (failed(&inner.id, "authentication", false), vec![]),
            (failed(&inner.id, "agentSilent", false), vec![]),
            (
                failed(&gate.id, "authentication", true),
                vec![gate.id.clone()],
            ),
            (failed(&inner.id, "agentRefused", true), both),
        ] {
            put(&temp.store, &inner.id, &outcome);
            let mut expected = expected;
            expected.sort();
            assert_eq!(marked(&temp.store), expected, "{outcome:?}");
        }
        // Первую причину не заменяет ни новый итог, ни чтение по открытому соединению.
        let by = inner.id.clone();
        for outcome in [
            VisitOutcome::RejectedBefore { server_id: by },
            VisitOutcome::Disconnected,
            VisitOutcome::Read { records: vec![] },
        ] {
            put(&temp.store, &inner.id, &outcome);
        }
        let store = temp.reopen();
        assert_eq!(marked(&store).len(), 2);
        let saved = list(&store).unwrap();
        assert!(saved
            .iter()
            .all(|visit| matches!(visit.outcome, VisitOutcome::Failed { .. })));
        connected(&store, &inner.id).unwrap();
        assert_eq!((marked(&store).len(), list(&store).unwrap().len()), (0, 0));
    }

    /// Отметку снимают новые данные для входа, но не заметки; новый пароль
    /// промежуточного снимает её и с тех, кто за ним.
    #[test]
    fn new_login_data_lift_the_mark_and_notes_do_not() {
        let temp = TempStore::new();
        temp.store.unlock_credentials("long enough").unwrap();
        let (mut gate, mut inner) = behind_a_gate(&temp);
        let rejection = failed(&inner.id, "authentication", true);
        put(&temp.store, &inner.id, &rejection);
        inner.is_new = false;
        inner.notes = "changed".to_string();
        inner.secrets = Default::default();
        crate::servers::save(&temp.store, &inner).unwrap();
        assert_eq!(marked(&temp.store), std::slice::from_ref(&inner.id));
        let password = || -> SecretChange {
            serde_json::from_value(json!({ "kind": "set", "value": "new" })).unwrap()
        };
        inner.secrets.password = password();
        crate::servers::save(&temp.store, &inner).unwrap();
        assert!(marked(&temp.store).is_empty());
        put(&temp.store, &inner.id, &rejection);
        gate.is_new = false;
        gate.secrets.password = password();
        crate::servers::save(&temp.store, &gate).unwrap();
        assert!(marked(&temp.store).is_empty());
    }

    /// Новый пароль или подключение пользователя посреди визита делают его неудачу
    /// неверной, а новая заметка нет.
    #[test]
    fn only_a_renewed_login_drops_the_failure_of_a_running_visit() {
        let temp = TempStore::new();
        temp.store.unlock_credentials("long enough").unwrap();
        let (mut gate, mut inner) = behind_a_gate(&temp);
        for server in [&mut gate, &mut inner] {
            server.is_new = false;
            server.secrets = Default::default();
        }
        let rejection = failed(&inner.id, "authentication", true);
        let visit = |meanwhile: &mut dyn FnMut()| {
            let servers = temp.store.list_servers().unwrap();
            let before = stamp(&way(&servers, &inner.id));
            meanwhile();
            remember(&temp.store, &inner.id, &before, &rejection, 1).unwrap();
            marked(&temp.store).len()
        };
        assert_eq!(visit(&mut || connected(&temp.store, &inner.id).unwrap()), 0);
        let mut renewed = gate.clone();
        renewed.secrets.password =
            serde_json::from_value(json!({ "kind": "set", "value": "new" })).unwrap();
        assert_eq!(
            visit(&mut || drop(crate::servers::save(&temp.store, &renewed).unwrap())),
            0
        );
        gate.notes = "changed".to_string();
        assert_eq!(
            visit(&mut || drop(crate::servers::save(&temp.store, &gate).unwrap())),
            1
        );
    }
}
