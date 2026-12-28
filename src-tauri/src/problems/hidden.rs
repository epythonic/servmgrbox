//! Скрытые проблемы: что пользователь видел и просил больше не показывать.
//!
//! Проблему узнают по серверу и ключу, который составляет интерфейс
//! (`disk:/var`). Рядом лежит уровень, с которым её скрыли: стало хуже — она
//! вернётся. Когда скрытое пора забыть, решает интерфейс. Вместе с сервером
//! строки удаляет сама база.

use crate::models::ProblemLevel;
use crate::problems::HiddenProblem;
use crate::storage::Store;
use crate::AppError;
use rusqlite::params;

/// Длиннее ключа не бывает: путь в Linux не длиннее 4096 байт, и буква пути
/// занимает до четырёх.
const MAX_KEY_BYTES: usize = 4 * 4096 + 64;

/// Всё скрытое на всех серверах. Уровень, которого эта версия не знает,
/// пропущен: проблему лучше показать лишний раз.
pub(crate) fn list(store: &Store) -> Result<Vec<HiddenProblem>, AppError> {
    let connection = store.connection()?;
    let mut statement = connection
        .prepare(
            "SELECT server_id, problem, level FROM hidden_problems ORDER BY server_id, problem",
        )
        .map_err(|error| format!("Could not read the hidden problems: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>)
        .map_err(|error| format!("Could not read the hidden problems: {error}"))?;
    Ok(rows
        .into_iter()
        .filter_map(|(server_id, problem, level)| {
            Some(HiddenProblem {
                server_id,
                problem,
                level: ProblemLevel::parse(&level)?,
            })
        })
        .collect())
}

/// Скрывает проблему с этим уровнем или, без уровня, забывает, что она скрыта.
/// Сервера, которого уже нет, запись не касается.
pub(crate) fn set(
    store: &Store,
    server_id: &str,
    problem: &str,
    level: Option<ProblemLevel>,
) -> Result<(), AppError> {
    if problem.is_empty() || problem.len() > MAX_KEY_BYTES {
        return Err("Invalid problem key".into());
    }
    let connection = store.connection()?;
    match level {
        Some(level) => connection.execute(
            "INSERT OR REPLACE INTO hidden_problems(server_id, problem, level)
             SELECT id, ?2, ?3 FROM servers WHERE id = ?1",
            params![server_id, problem, level.word()],
        ),
        None => connection.execute(
            "DELETE FROM hidden_problems WHERE server_id = ?1 AND problem = ?2",
            params![server_id, problem],
        ),
    }
    .map(|_| ())
    .map_err(|error| format!("Could not save the hidden problems: {error}").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::storage::tests::{draft, save, TempStore};

    /// Хранилище с сервером и его идентификатор.
    fn one_server() -> (TempStore, String) {
        let temp = TempStore::new();
        let id = save(&temp.store, &draft("alpha")).id;
        (temp, id)
    }

    /// Скрытое переживает перезапуск, повтор меняет уровень, а возврат его стирает.
    #[test]
    fn a_hidden_problem_survives_a_restart() {
        let (temp, id) = one_server();
        set(&temp.store, &id, "disk:/var", Some(ProblemLevel::Critical)).unwrap();
        set(&temp.store, &id, "disk:/var", Some(ProblemLevel::Attention)).unwrap();
        set(&temp.store, &id, "reboot", Some(ProblemLevel::Notice)).unwrap();
        let store = temp.reopen();
        let read: Vec<_> = list(&store)
            .unwrap()
            .into_iter()
            .map(|hidden| (hidden.problem, hidden.level))
            .collect();
        assert_eq!(
            read,
            [
                ("disk:/var".to_string(), ProblemLevel::Attention),
                ("reboot".to_string(), ProblemLevel::Notice)
            ]
        );
        set(&store, &id, "disk:/var", None).unwrap();
        assert_eq!(list(&store).unwrap().len(), 1);
    }

    /// С сервером уходит и скрытое, а запись о сервере, которого нет, не остаётся.
    #[test]
    fn a_deleted_server_takes_its_hidden_problems() {
        let (temp, id) = one_server();
        set(&temp.store, &id, "memory", Some(ProblemLevel::Critical)).unwrap();
        crate::servers::delete(&temp.store, &id).unwrap();
        assert!(list(&temp.store).unwrap().is_empty());
        set(&temp.store, &id, "memory", Some(ProblemLevel::Critical)).unwrap();
        assert!(list(&temp.store).unwrap().is_empty());
        assert!(set(&temp.store, &id, "", None).is_err());
    }
}
