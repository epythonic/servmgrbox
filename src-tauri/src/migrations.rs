//! Обновление схемы базы приложения.
//!
//! Номер версии лежит в таблице `schema_version`. Каждый шаг [`STEPS`]
//! поднимает её на единицу, недостающие шаги выполняются одной транзакцией:
//! база либо обновлена целиком, либо осталась прежней. Старый шаг не меняют,
//! для новой схемы добавляют следующий.

use rusqlite::{Connection, Transaction, TransactionBehavior};

/// Шаг обновления. Выполняется внутри транзакции и сам её не завершает.
type Step = fn(&Transaction) -> rusqlite::Result<()>;

/// Шаги по порядку: первый даёт версию 1, второй версию 2 и так далее.
const STEPS: &[Step] = &[
    create_profiles,
    add_workspace,
    mark_commands,
    remember_hidden_problems,
    remember_summaries,
    add_agent_login,
    add_server_card,
    remember_inventory,
    remember_visits,
    remember_shared_ids,
    remember_messages,
];

/// Почему базу не удалось привести к нужной схеме.
#[derive(Debug)]
pub(crate) enum UpgradeError {
    /// Базу уже обновила более новая версия приложения; её не трогали.
    TooNew { found: usize, supported: usize },
    /// Файл не читается или шаг обновления не выполнился; изменения отменены.
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for UpgradeError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}

/// Приводит базу к последней версии. Базу новее приложения оставляет как есть.
pub(crate) fn upgrade(connection: &mut Connection) -> Result<(), UpgradeError> {
    run(connection, STEPS)
}

/// То же с произвольным списком шагов: тестам нужен шаг, который ломается.
fn run(connection: &mut Connection, steps: &[Step]) -> Result<(), UpgradeError> {
    // Проверка до транзакции на запись: базу новее приложения нельзя даже
    // блокировать, а у обновлённой нечего менять.
    if supported_version(connection, steps.len())? == steps.len() {
        return Ok(());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Второй раз — уже под блокировкой: базу мог обновить другой экземпляр.
    let found = supported_version(&transaction, steps.len())?;
    for step in &steps[found..] {
        step(&transaction)?;
    }
    transaction.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL);
         DELETE FROM schema_version;",
    )?;
    transaction.execute(
        "INSERT INTO schema_version(version) VALUES (?1)",
        [steps.len() as u32],
    )?;
    transaction.commit()?;
    Ok(())
}

/// Версия схемы или ошибка, если приложение её ещё не знает.
fn supported_version(connection: &Connection, supported: usize) -> Result<usize, UpgradeError> {
    let found = version(connection)?;
    if found > supported {
        return Err(UpgradeError::TooNew { found, supported });
    }
    Ok(found)
}

/// Версия схемы; 0 у новой базы.
fn version(connection: &Connection) -> rusqlite::Result<usize> {
    if !has_table(connection, "schema_version")? {
        return Ok(0);
    }
    connection.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_version",
        [],
        |row| Ok(row.get::<_, u32>(0)? as usize),
    )
}

/// Есть ли в базе таблица с таким именем.
fn has_table(connection: &Connection, name: &str) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
        [name],
        |row| row.get(0),
    )
}

/// Таблицы версии 1: сервер и то, что принадлежит ему и уходит вместе с ним.
/// Промежуточный сервер — исключение: без него сервер остаётся.
const FIRST_TABLES: [(&str, &str); 4] = [
    (
        "servers",
        "id TEXT NOT NULL PRIMARY KEY, name TEXT NOT NULL,
         host TEXT NOT NULL, username TEXT NOT NULL, port INTEGER NOT NULL,
         auth_method TEXT NOT NULL, key_path TEXT,
         group_name TEXT, tags_json TEXT NOT NULL DEFAULT '[]', favorite INTEGER NOT NULL DEFAULT 0,
         created_at TEXT NOT NULL, updated_at TEXT NOT NULL, last_connected_at TEXT,
         jump_host_id TEXT REFERENCES servers (id) ON DELETE SET NULL",
    ),
    (
        "server_notes",
        "server_id TEXT NOT NULL PRIMARY KEY REFERENCES servers (id) ON DELETE CASCADE,
         notes TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL",
    ),
    (
        // Команда без сервера годится для любого.
        "saved_commands",
        "id TEXT NOT NULL PRIMARY KEY,
         server_id TEXT REFERENCES servers (id) ON DELETE CASCADE,
         name TEXT NOT NULL, command TEXT NOT NULL",
    ),
    (
        "tunnels",
        "id TEXT NOT NULL PRIMARY KEY,
         server_id TEXT NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
         name TEXT NOT NULL, kind TEXT NOT NULL,
         bind_host TEXT NOT NULL, bind_port INTEGER NOT NULL,
         target_host TEXT NOT NULL, target_port INTEGER NOT NULL",
    ),
];

/// Версия 1: серверы, заметки о них, сохранённые команды и туннели. Таблицу,
/// которая уже есть, не трогает.
fn create_profiles(transaction: &Transaction) -> rusqlite::Result<()> {
    for (table, columns) in FIRST_TABLES {
        transaction.execute(
            &format!("CREATE TABLE IF NOT EXISTS {table} ({columns})"),
            [],
        )?;
    }
    Ok(())
}

/// Версия 2: открытые вкладки и настройки приложения.
fn add_workspace(transaction: &Transaction) -> rusqlite::Result<()> {
    // Номер версии 1 не меняли, когда добавляли таблицы и столбцы: прежний код
    // досоздавал их при каждом запуске. Поэтому в базе версии 1 может не быть
    // любой таблицы, кроме серверов, и столбца промежуточного сервера.
    create_profiles(transaction)?;
    let has_jump_host: bool = transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('servers') WHERE name = 'jump_host_id')",
        [],
        |row| row.get(0),
    )?;
    if !has_jump_host {
        transaction.execute_batch(
            "ALTER TABLE servers
             ADD COLUMN jump_host_id TEXT REFERENCES servers(id) ON DELETE SET NULL;",
        )?;
    }
    transaction.execute_batch(
        "CREATE TABLE workspace_tabs (
            server_id TEXT PRIMARY KEY NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            section TEXT NOT NULL
         );
         CREATE TABLE app_settings (
            key TEXT PRIMARY KEY NOT NULL,
            value TEXT NOT NULL
         );",
    )
}

/// Версия 3: у сохранённой команды есть отметки «от root» и «спрашивать».
fn mark_commands(transaction: &Transaction) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "ALTER TABLE saved_commands ADD COLUMN as_root INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE saved_commands ADD COLUMN ask INTEGER NOT NULL DEFAULT 0;",
    )
}

/// Версия 4: проблемы серверов, которые пользователь скрыл.
fn remember_hidden_problems(transaction: &Transaction) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "CREATE TABLE hidden_problems (
            server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            problem TEXT NOT NULL,
            level TEXT NOT NULL,
            PRIMARY KEY (server_id, problem)
         );",
    )
}

/// Версия 5: последнее известное о состоянии сервера. Пустой столбец — сервер
/// этого не сообщил.
fn remember_summaries(transaction: &Transaction) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "CREATE TABLE server_summaries (
            server_id TEXT PRIMARY KEY NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            read_at INTEGER NOT NULL,
            memory_percent REAL,
            disk_mount TEXT,
            disk_percent REAL,
            load REAL,
            cores INTEGER,
            problems INTEGER NOT NULL,
            level TEXT
         );",
    )
}

/// Версия 6: вход через ssh-agent. `agent_key` — открытый ключ, которым входить,
/// `agent_path` — адрес агента; пусто, если он системный.
fn add_agent_login(transaction: &Transaction) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "ALTER TABLE servers ADD COLUMN agent_key TEXT;
         ALTER TABLE servers ADD COLUMN agent_path TEXT;",
    )
}

/// Версия 7: карточка сервера. Пустая строка — не указано.
fn add_server_card(transaction: &Transaction) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "ALTER TABLE servers ADD COLUMN responsible TEXT NOT NULL DEFAULT '';
         ALTER TABLE servers ADD COLUMN hosting TEXT NOT NULL DEFAULT '';
         ALTER TABLE servers ADD COLUMN backup_place TEXT NOT NULL DEFAULT '';
         ALTER TABLE servers ADD COLUMN backup_checked_on TEXT NOT NULL DEFAULT '';
         ALTER TABLE servers ADD COLUMN caution TEXT NOT NULL DEFAULT '';",
    )
}

/// Версия 8: опись серверов. Содержимое части — JSON: база по нему не ищет.
/// `failed_at`, `gap` и `detail` говорят о последней неудаче после `read_at`.
fn remember_inventory(transaction: &Transaction) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "CREATE TABLE server_inventory (
            server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            part TEXT NOT NULL,
            read_at INTEGER,
            as_root INTEGER NOT NULL,
            complete INTEGER NOT NULL,
            content TEXT,
            failed_at INTEGER,
            gap TEXT,
            detail TEXT NOT NULL,
            PRIMARY KEY (server_id, part)
         );",
    )
}

/// Версия 9: последний неудачный визит обхода. `rejected` — сервер отклонил вход, и
/// без пользователя на него больше не входят.
fn remember_visits(transaction: &Transaction) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "CREATE TABLE server_visits (
            server_id TEXT PRIMARY KEY NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
            visited_at INTEGER NOT NULL,
            outcome TEXT NOT NULL,
            rejected INTEGER NOT NULL
         );",
    )
}

/// Версия 10: номер, под которым загруженный сервер знают файлы со списком. Пусто у
/// серверов, заведённых здесь: их файлы знают под собственным номером.
fn remember_shared_ids(transaction: &Transaction) -> rusqlite::Result<()> {
    transaction.execute_batch("ALTER TABLE servers ADD COLUMN shared_id TEXT;")
}

/// Версия 11: сообщения о серверах. Без сервера — сообщение обо всех сразу. Слова
/// интерфейс строит из факта сам, чтобы они следовали за языком.
fn remember_messages(transaction: &Transaction) -> rusqlite::Result<()> {
    transaction.execute_batch(
        "CREATE TABLE server_messages (
            id TEXT PRIMARY KEY NOT NULL,
            server_id TEXT REFERENCES servers(id) ON DELETE CASCADE,
            topic TEXT NOT NULL,
            level TEXT NOT NULL,
            fact TEXT NOT NULL,
            started_at INTEGER NOT NULL,
            raised_at INTEGER NOT NULL,
            checked_at INTEGER NOT NULL,
            ended_at INTEGER,
            outcome TEXT NOT NULL,
            times INTEGER NOT NULL,
            seen INTEGER NOT NULL
         );",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// База версии 1 в том виде, в каком её создавали первые выпуски: без
    /// промежуточных серверов, с одним сервером, заметкой и туннелем.
    fn first_release() -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE schema_version (version INTEGER NOT NULL);
                 INSERT INTO schema_version VALUES (1);
                 CREATE TABLE servers (
                    id TEXT PRIMARY KEY NOT NULL, name TEXT NOT NULL, host TEXT NOT NULL,
                    username TEXT NOT NULL, port INTEGER NOT NULL, auth_method TEXT NOT NULL,
                    key_path TEXT, group_name TEXT, tags_json TEXT NOT NULL DEFAULT '[]',
                    favorite INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL, last_connected_at TEXT
                 );
                 CREATE TABLE server_notes (
                    server_id TEXT PRIMARY KEY NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
                    notes TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL
                 );
                 INSERT INTO servers (id, name, host, username, port, auth_method, created_at, updated_at)
                 VALUES ('s1', 'alpha', '192.0.2.1', 'root', 22, 'password', 'now', 'now');
                 INSERT INTO server_notes VALUES ('s1', 'заметка', 'now');",
            )
            .unwrap();
        connection
    }

    /// Число строк, которое возвращает запрос.
    fn count(connection: &Connection, query: &str) -> i64 {
        connection.query_row(query, [], |row| row.get(0)).unwrap()
    }

    /// Новая база сразу получает последнюю версию, повторный запуск её не меняет.
    #[test]
    fn a_new_database_gets_the_latest_version() {
        let mut connection = Connection::open_in_memory().unwrap();
        for _ in 0..2 {
            upgrade(&mut connection).unwrap();
            assert_eq!(version(&connection).unwrap(), STEPS.len());
            assert_eq!(count(&connection, "SELECT COUNT(*) FROM schema_version"), 1);
        }
    }

    /// Столбцы таблицы по порядку: имя, тип, ключ, обязательность, значение по
    /// умолчанию и куда ссылается.
    fn columns(connection: &Connection, table: &str) -> Vec<String> {
        connection
            .prepare(
                "SELECT c.name || ' ' || c.type || iif(c.pk, ' key', '')
                     || iif(c.\"notnull\", ' required', '')
                     || coalesce(' = ' || c.dflt_value, '')
                     || coalesce(' -> ' || f.\"table\" || '.' || f.\"to\" || ' ' || f.on_delete, '')
                 FROM pragma_table_info(?1) c
                 LEFT JOIN pragma_foreign_key_list(?1) f ON f.\"from\" = c.name
                 ORDER BY c.cid",
            )
            .unwrap()
            .query_map([table], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// Первая версия схемы выпущена: базы с ней уже есть, и новая база обязана быть
    /// такой же до столбца.
    #[test]
    fn the_first_version_never_changes() {
        let mut connection = Connection::open_in_memory().unwrap();
        run(&mut connection, &STEPS[..1]).unwrap();
        let expected: [(&str, &[&str]); 4] = [
            (
                "servers",
                &[
                    "id TEXT key required",
                    "name TEXT required",
                    "host TEXT required",
                    "username TEXT required",
                    "port INTEGER required",
                    "auth_method TEXT required",
                    "key_path TEXT",
                    "group_name TEXT",
                    "tags_json TEXT required = '[]'",
                    "favorite INTEGER required = 0",
                    "created_at TEXT required",
                    "updated_at TEXT required",
                    "last_connected_at TEXT",
                    "jump_host_id TEXT -> servers.id SET NULL",
                ],
            ),
            (
                "server_notes",
                &[
                    "server_id TEXT key required -> servers.id CASCADE",
                    "notes TEXT required = ''",
                    "updated_at TEXT required",
                ],
            ),
            (
                "saved_commands",
                &[
                    "id TEXT key required",
                    "server_id TEXT -> servers.id CASCADE",
                    "name TEXT required",
                    "command TEXT required",
                ],
            ),
            (
                "tunnels",
                &[
                    "id TEXT key required",
                    "server_id TEXT required -> servers.id CASCADE",
                    "name TEXT required",
                    "kind TEXT required",
                    "bind_host TEXT required",
                    "bind_port INTEGER required",
                    "target_host TEXT required",
                    "target_port INTEGER required",
                ],
            ),
        ];
        for (table, columns_of) in expected {
            assert_eq!(columns(&connection, table), columns_of, "{table}");
        }
        let others = "SELECT COUNT(*) FROM sqlite_schema WHERE sql IS NOT NULL";
        assert_eq!(count(&connection, others), 5, "the four and schema_version");
    }

    /// База первого выпуска сохраняет данные и получает недостающий столбец.
    #[test]
    fn the_first_release_keeps_its_servers() {
        let mut connection = first_release();
        upgrade(&mut connection).unwrap();
        assert_eq!(version(&connection).unwrap(), STEPS.len());
        assert_eq!(
            count(
                &connection,
                "SELECT COUNT(*) FROM servers JOIN server_notes ON server_id = id
                 WHERE name = 'alpha' AND notes = 'заметка' AND jump_host_id IS NULL"
            ),
            1
        );
        assert!(has_table(&connection, "workspace_tabs").unwrap());
    }

    /// База версии 1 без таблиц, появившихся позже: они создаются, серверы целы.
    #[test]
    fn tables_added_under_the_same_version_are_created() {
        let mut connection = first_release();
        connection
            .execute_batch("DROP TABLE server_notes;")
            .unwrap();
        upgrade(&mut connection).unwrap();
        for table in ["server_notes", "saved_commands", "tunnels"] {
            assert!(has_table(&connection, table).unwrap(), "{table}");
        }
        assert_eq!(count(&connection, "SELECT COUNT(*) FROM servers"), 1);
    }

    /// Команды, сохранённые раньше, остаются как были: не от root, без вопроса.
    #[test]
    fn old_commands_get_no_marks() {
        let mut connection = first_release();
        run(&mut connection, &STEPS[..2]).unwrap();
        connection
            .execute_batch("INSERT INTO saved_commands VALUES ('c1', NULL, 'Диск', 'df -h');")
            .unwrap();
        upgrade(&mut connection).unwrap();
        assert_eq!(
            count(
                &connection,
                "SELECT COUNT(*) FROM saved_commands
                 WHERE command = 'df -h' AND as_root = 0 AND ask = 0"
            ),
            1
        );
    }

    /// База версии 2.0.0 получает таблицу скрытых проблем и сохраняет остальное.
    #[test]
    fn the_previous_version_gets_hidden_problems() {
        let mut connection = first_release();
        run(&mut connection, &STEPS[..3]).unwrap();
        assert!(!has_table(&connection, "hidden_problems").unwrap());
        upgrade(&mut connection).unwrap();
        assert_eq!(
            count(&connection, "SELECT COUNT(*) FROM hidden_problems"),
            0
        );
        assert_eq!(count(&connection, "SELECT COUNT(*) FROM servers"), 1);
    }

    /// База, где уже скрывали проблемы, получает таблицу сводок и помнит скрытое.
    #[test]
    fn hidden_problems_stay_when_summaries_appear() {
        let mut connection = first_release();
        run(&mut connection, &STEPS[..4]).unwrap();
        connection
            .execute_batch("INSERT INTO hidden_problems VALUES ('s1', 'reboot', 'notice');")
            .unwrap();
        upgrade(&mut connection).unwrap();
        for (table, rows) in [("hidden_problems", 1), ("server_summaries", 0)] {
            let query = format!("SELECT COUNT(*) FROM {table}");
            assert_eq!(count(&connection, &query), rows, "{table}");
        }
    }

    /// Прежние серверы входят тем же способом, что и раньше.
    #[test]
    fn old_servers_keep_their_login() {
        let mut connection = first_release();
        run(&mut connection, &STEPS[..5]).unwrap();
        upgrade(&mut connection).unwrap();
        assert_eq!(
            count(
                &connection,
                "SELECT COUNT(*) FROM servers
                 WHERE auth_method = 'password' AND agent_key IS NULL AND agent_path IS NULL"
            ),
            1
        );
    }

    /// У прежних серверов группа, метки и заметки на месте, а карточка пуста.
    #[test]
    fn old_servers_get_an_empty_card() {
        let mut connection = first_release();
        connection
            .execute_batch("UPDATE servers SET group_name = 'acme', tags_json = '[\"web\"]';")
            .unwrap();
        run(&mut connection, &STEPS[..6]).unwrap();
        upgrade(&mut connection).unwrap();
        assert_eq!(
            count(
                &connection,
                "SELECT COUNT(*) FROM servers JOIN server_notes ON server_id = id
                 WHERE group_name = 'acme' AND tags_json = '[\"web\"]' AND notes = 'заметка'
                 AND responsible || hosting || backup_place || backup_checked_on || caution = ''"
            ),
            1
        );
    }

    /// Прежние серверы остаются на месте и файлам известны под собственным номером.
    #[test]
    fn old_servers_have_no_shared_id() {
        let mut connection = first_release();
        run(&mut connection, &STEPS[..9]).unwrap();
        upgrade(&mut connection).unwrap();
        assert_eq!(
            count(
                &connection,
                "SELECT COUNT(*) FROM servers WHERE name = 'alpha' AND shared_id IS NULL"
            ),
            1
        );
    }

    /// База прошлого выпуска получает пустые сообщения, а серверы остаются.
    #[test]
    fn the_previous_release_gets_no_messages() {
        let mut connection = first_release();
        run(&mut connection, &STEPS[..10]).unwrap();
        assert!(!has_table(&connection, "server_messages").unwrap());
        upgrade(&mut connection).unwrap();
        assert_eq!(version(&connection).unwrap(), 11);
        assert_eq!(count(&connection, "SELECT COUNT(*) FROM servers"), 1);
        assert_eq!(
            count(&connection, "SELECT COUNT(*) FROM server_messages"),
            0
        );
    }

    /// Сломавшийся шаг отменяет и те, что выполнились до него.
    #[test]
    fn a_failed_step_leaves_the_database_as_it_was() {
        let mut connection = first_release();
        let broken: &[Step] = &[create_profiles, add_workspace, |transaction| {
            transaction.execute_batch("CREATE TABLE extra (id INTEGER); SELECT nothing;")
        }];
        assert!(matches!(
            run(&mut connection, broken),
            Err(UpgradeError::Database(_))
        ));
        assert_eq!(version(&connection).unwrap(), 1);
        assert!(!has_table(&connection, "extra").unwrap());
        assert!(!has_table(&connection, "workspace_tabs").unwrap());
        assert_eq!(count(&connection, "SELECT COUNT(*) FROM servers"), 1);
    }

    /// База новее приложения не меняется, и ошибка называет обе версии.
    #[test]
    fn a_newer_database_is_refused() {
        let mut connection = first_release();
        connection
            .execute("UPDATE schema_version SET version = 99", [])
            .unwrap();
        match upgrade(&mut connection) {
            Err(UpgradeError::TooNew { found, supported }) => {
                assert_eq!((found, supported), (99, STEPS.len()));
            }
            other => panic!("unexpected result: {other:?}"),
        }
        assert_eq!(version(&connection).unwrap(), 99);
        assert!(!has_table(&connection, "workspace_tabs").unwrap());
    }
}
