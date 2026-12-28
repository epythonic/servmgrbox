//! Файл со списком серверов: запасная копия и перенос на другой компьютер.
//!
//! Файл всегда зашифрован паролем пользователя, секретов в нём нет. Загрузка
//! только добавляет: сначала показывает, что в файле, потом пишет всё новое одной
//! транзакцией. К серверам модуль не подключается.

mod plan;

use crate::models::{AuthMethod, ServerCard, ServerProfile};
use crate::sealed_file::{derive_key, new_salt, replace_file, Format, Unreadable};
use crate::server_failure::{ServerField, ServerReason};
use crate::server_list_failure::{ServerListFailure, ServerListReason};
use crate::servers;
use crate::storage::{server_list, Store};
use crate::AppError;
use chrono::{Days, Local, NaiveDate};
use plan::{differs, plan, Here, Outcome};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Component, Path};
use zeroize::Zeroizing;

/// Сервер из файла со списком. Всё написано не здесь: показывать только текстом.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListServer {
    pub name: String,
    pub host: String,
    /// Как в файле, хоть бы такого порта и не было.
    pub port: u32,
    pub username: String,
}

/// Сервер из файла, который на этом компьютере уже есть.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownListServer {
    #[serde(flatten)]
    pub server: ListServer,
    /// Как он называется здесь.
    pub name_here: String,
    /// В файле он описан иначе; загрузка его всё равно не меняет.
    pub differs: bool,
}

/// Сервер из файла, который загрузить нельзя.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefusedListServer {
    #[serde(flatten)]
    pub server: ListServer,
    pub(crate) reason: ServerReason,
    pub(crate) field: Option<ServerField>,
}

/// Что в файле со списком серверов и что с этим сделает загрузка.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerListPreview {
    /// Отпечаток файла: загрузка сверит, что он всё тот же.
    pub fingerprint: String,
    /// День выгрузки, `ГГГГ-ММ-ДД`.
    pub exported_on: String,
    /// Новые: их добавит загрузка.
    pub added: Vec<ListServer>,
    /// Уже есть: останутся как были.
    pub known: Vec<KnownListServer>,
    pub refused: Vec<RefusedListServer>,
}

const FORMAT: Format = Format {
    magic: b"SERVMGRBOX-SERVERS",
    version: 1,
    bound: true,
};
/// Самый большой файл, который приложение пишет и читает.
const FILE_LIMIT: u64 = 8 * 1024 * 1024;
/// Сколько серверов бывает в одном файле.
const SERVER_LIMIT: usize = 2000;
/// Сколько знаков в пароле файла не меньше.
const MIN_PASSWORD_LENGTH: usize = 8;

/// Сервер, каким он записан в файле. Избранное, время подключений и всё
/// собранное с сервера сюда не входят.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileServer {
    /// Номер, по которому файл узнают при повторной загрузке.
    id: String,
    name: String,
    host: String,
    // Шире диапазона портов: негодный порт надо назвать, а не потерять с ним весь файл.
    port: u32,
    username: String,
    auth_method: AuthMethod,
    /// Путь к ключу; в домашней папке начинается с `~`.
    #[serde(default)]
    key_path: Option<String>,
    /// Открытый ключ для входа через агент.
    #[serde(default)]
    agent_key: Option<String>,
    /// Адрес агента; в домашней папке начинается с `~`.
    #[serde(default)]
    agent_path: Option<String>,
    /// Номер промежуточного сервера в этом же файле.
    #[serde(default)]
    jump_host: Option<String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    card: ServerCard,
}

/// Содержимое файла после расшифровки.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    /// День выгрузки по календарю того компьютера.
    exported_on: NaiveDate,
    servers: Vec<FileServer>,
}

impl FileServer {
    /// Запись для файла. `shared` — номера, под которыми загруженные серверы
    /// знают файлы.
    fn of(server: &ServerProfile, shared: &HashMap<String, String>, home: Option<&Path>) -> Self {
        let known_as = |id: &String| shared.get(id).unwrap_or(id).clone();
        let short = |path: &String| shorten(path, home);
        Self {
            id: known_as(&server.id),
            name: server.name.clone(),
            host: server.host.clone(),
            port: server.port.into(),
            username: server.username.clone(),
            auth_method: server.auth_method.clone(),
            key_path: server.key_path.as_ref().map(short),
            agent_key: server.agent_key.clone(),
            agent_path: server.agent_path.as_ref().map(short),
            jump_host: server.jump_host_id.as_ref().map(known_as),
            group: server.group_name.clone(),
            tags: server.tags.clone(),
            notes: server.notes.clone(),
            card: server.card.clone(),
        }
    }
}

/// Отказ без слов системы.
fn failure(reason: ServerListReason) -> AppError {
    ServerListFailure::new(reason, "").into()
}

/// Путь в домашней папке, записанный через `~`: на другом компьютере она другая, а
/// имя пользователя этого компьютера никому не нужно.
fn shorten(path: &str, home: Option<&Path>) -> String {
    let inside = home
        // У корня диска внутри всё: такая домашняя папка ничего не говорит.
        .filter(|home| home.parent().is_some())
        .and_then(|home| Path::new(path).strip_prefix(home).ok());
    let Some(inside) = inside else {
        return path.to_string();
    };
    let parts = inside.components().filter_map(|part| match part {
        Component::CurDir => None,
        part => part.as_os_str().to_str(),
    });
    std::iter::once("~")
        .chain(parts)
        .collect::<Vec<_>>()
        .join("/")
}

/// Номера, под которыми серверы этого компьютера знают файлы.
fn shared_ids(connection: &Connection) -> rusqlite::Result<HashMap<String, String>> {
    connection
        .prepare("SELECT id, shared_id FROM servers WHERE shared_id IS NOT NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// Читает файл целиком, если он начинается как список серверов. Остальное не
/// читается, каким бы большим ни было.
fn read(path: &Path) -> Result<Vec<u8>, AppError> {
    let not_read = |error: std::io::Error| {
        AppError::from(ServerListFailure::new(ServerListReason::NotRead, error))
    };
    // Чтение канала или устройства могло бы не кончиться никогда.
    if !fs::metadata(path).map_err(not_read)?.is_file() {
        return Err(failure(ServerListReason::NotList));
    }
    let mut file = File::open(path).map_err(not_read)?;
    let mut bytes = Vec::new();
    let header = FORMAT.magic.len() as u64 + 1;
    file.by_ref()
        .take(header)
        .read_to_end(&mut bytes)
        .map_err(not_read)?;
    FORMAT.strip(&bytes).map_err(unreadable)?;
    file.take(FILE_LIMIT + 1 - header)
        .read_to_end(&mut bytes)
        .map_err(not_read)?;
    if bytes.len() as u64 > FILE_LIMIT {
        return Err(failure(ServerListReason::TooLarge));
    }
    FORMAT.parse(&bytes).map_err(unreadable)?;
    Ok(bytes)
}

/// Отказ разобрать файл.
fn unreadable(problem: Unreadable) -> AppError {
    failure(match problem {
        Unreadable::Foreign => ServerListReason::NotList,
        Unreadable::OtherVersion(version) if version > FORMAT.version => ServerListReason::TooNew,
        Unreadable::OtherVersion(_) | Unreadable::CutOff => ServerListReason::Damaged,
    })
}

/// Расшифровывает файл и разбирает содержимое.
fn open(bytes: &[u8], password: &str) -> Result<Document, AppError> {
    let sealed = FORMAT.parse(bytes).map_err(unreadable)?;
    let key = derive_key(password, &sealed.salt)?;
    let plaintext = FORMAT
        .open(&sealed, &key)
        .ok_or_else(|| failure(ServerListReason::NotOpened))?;
    // Содержимое подлинное, раз расшифровалось, но приложение его не знает.
    let document: Document =
        serde_json::from_slice(&plaintext).map_err(|_| failure(ServerListReason::TooNew))?;
    if document.servers.len() > SERVER_LIMIT {
        return Err(failure(ServerListReason::TooLarge));
    }
    let ids: HashSet<&str> = document.servers.iter().map(|one| one.id.as_str()).collect();
    if ids.len() != document.servers.len() {
        return Err(failure(ServerListReason::TooNew));
    }
    Ok(document)
}

/// Шифрует содержимое новым ключом из пароля.
fn seal(document: &Document, password: &str) -> Result<Vec<u8>, AppError> {
    let not_written =
        |error: String| AppError::from(ServerListFailure::new(ServerListReason::NotWritten, error));
    let plaintext = Zeroizing::new(
        serde_json::to_vec(document).map_err(|error| not_written(error.to_string()))?,
    );
    let salt = new_salt();
    let key = derive_key(password, &salt)?;
    FORMAT
        .seal(&key, &salt, &plaintext)
        .map_err(|error| not_written(error.to_string()))
}

/// Каким днём проверять карточки из файла. Там, где его выгрузили, день мог уже
/// наступить, а здесь ещё нет; дальше чем на сутки часовые пояса не расходятся.
fn day_of(document: &Document) -> NaiveDate {
    let today = Local::now().date_naive();
    let tomorrow = today.checked_add_days(Days::new(1)).unwrap_or(today);
    document.exported_on.clamp(today, tomorrow)
}

/// Отпечаток файла: по нему загрузка узнаёт, что показывали именно его.
fn fingerprint(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Список ли это серверов и по силам ли он этой версии. Пароль не нужен.
pub(crate) fn check_file(path: &Path) -> Result<(), AppError> {
    read(path).map(drop)
}

/// Выгружает все серверы и отвечает, сколько их в файле. Мастер-пароль не нужен:
/// секретов в файле нет. Файл встаёт на место прежнего, только когда записанное
/// прочитано и расшифровано.
pub(crate) fn export(store: &Store, path: &Path, password: &str) -> Result<usize, AppError> {
    if password.chars().count() < MIN_PASSWORD_LENGTH {
        return Err(failure(ServerListReason::TooShort));
    }
    let home = dirs::home_dir();
    let servers: Vec<FileServer> = {
        let connection = store.connection()?;
        let shared = shared_ids(&connection).map_err(|error| error.to_string())?;
        server_list(&connection)?
            .iter()
            .map(|server| FileServer::of(server, &shared, home.as_deref()))
            .collect()
    };
    let document = Document {
        exported_on: Local::now().date_naive(),
        servers,
    };
    let bytes = seal(&document, password)?;
    // Такой файл приложение само потом не прочитало бы.
    if document.servers.len() > SERVER_LIMIT || bytes.len() as u64 > FILE_LIMIT {
        return Err(failure(ServerListReason::TooLarge));
    }
    replace_file(path, &bytes, |written| {
        let back = read(written).and_then(|bytes| open(&bytes, password));
        if back.is_ok_and(|back| back == document) {
            return Ok(());
        }
        Err(std::io::Error::other(
            "The written file did not read back the same",
        ))
    })
    .map_err(|error| AppError::from(ServerListFailure::new(ServerListReason::NotWritten, error)))?;
    Ok(document.servers.len())
}

/// Показывает, что будет с каждым сервером файла. Список не меняется.
pub(crate) fn preview(
    store: &Store,
    path: &Path,
    password: &str,
) -> Result<ServerListPreview, AppError> {
    let bytes = read(path)?;
    let document = open(&bytes, password)?;
    let (servers, shared) = {
        let connection = store.connection()?;
        let shared = shared_ids(&connection).map_err(|error| error.to_string())?;
        (server_list(&connection)?, shared)
    };
    let home = dirs::home_dir();
    let here = Here {
        servers: &servers,
        shared: &shared,
        home: home.as_deref(),
    };
    let plan = plan(&document.servers, &here, day_of(&document));
    let mut preview = ServerListPreview {
        fingerprint: fingerprint(&bytes),
        exported_on: document.exported_on.to_string(),
        added: Vec::new(),
        known: Vec::new(),
        refused: Vec::new(),
    };
    for (place, (server, outcome)) in document.servers.iter().zip(&plan.outcomes).enumerate() {
        let shown = ListServer {
            name: server.name.clone(),
            host: server.host.clone(),
            port: server.port,
            username: server.username.clone(),
        };
        match outcome {
            Outcome::New(_) => preview.added.push(shown),
            Outcome::Known(id) => preview.known.push(KnownListServer {
                server: shown,
                name_here: servers
                    .iter()
                    .find(|server| server.id == *id)
                    .map(|server| server.name.clone())
                    .unwrap_or_default(),
                differs: differs(place, &document.servers, &plan, &here),
            }),
            Outcome::Refused(failure) => preview.refused.push(RefusedListServer {
                server: shown,
                reason: failure.reason,
                field: failure.field,
            }),
        }
    }
    Ok(preview)
}

/// Добавляет новые серверы файла, все или ни одного, и отвечает, сколько их.
/// Имеющиеся не меняются. `shown` — отпечаток файла, содержимое которого видел
/// пользователь.
pub(crate) fn import(
    store: &Store,
    path: &Path,
    password: &str,
    shown: &str,
) -> Result<usize, AppError> {
    let bytes = read(path)?;
    if fingerprint(&bytes) != shown {
        return Err(failure(ServerListReason::Changed));
    }
    let document = open(&bytes, password)?;
    let mut connection = store.connection()?;
    let transaction = connection.transaction().map_err(servers::not_written)?;
    let known = server_list(&transaction)?;
    let shared = shared_ids(&transaction).map_err(servers::not_written)?;
    let here = Here {
        servers: &known,
        shared: &shared,
        home: None,
    };
    let plan = plan(&document.servers, &here, day_of(&document));
    for place in &plan.order {
        let Outcome::New(server) = &plan.outcomes[*place] else {
            continue;
        };
        servers::write(&transaction, server).map_err(servers::not_written)?;
        transaction
            .execute(
                "UPDATE servers SET shared_id = ?2 WHERE id = ?1",
                [&server.id, &document.servers[*place].id],
            )
            .map_err(servers::not_written)?;
    }
    transaction.commit().map_err(servers::not_written)?;
    Ok(plan.order.len())
}

#[cfg(test)]
mod tests;
