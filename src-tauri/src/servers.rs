//! Сохранённые серверы: запись, копия, удаление и то, какие соединения при этом
//! перестают быть верными.
//!
//! Сервер и его секреты сохраняются вместе: профиль пишется в транзакции, которая
//! завершается только после записи хранилища паролей. Соединения модуль не
//! закрывает, а называет серверы, у которых их надо закрыть.

use crate::credentials::{Secret, SecretChange, SecretChanges};
use crate::host_name::{self, HostProblem};
use crate::inventory::{records, visits};
use crate::models::{AuthMethod, ServerCard, ServerDraft, ServerProfile, SummaryAddress};
use crate::problems::messages;
use crate::server_failure::{ServerFailure, ServerField, ServerReason};
use crate::server_summaries;
use crate::ssh;
use crate::ssh_agent;
use crate::storage::{server_by_id, server_list, Store};
use crate::AppError;
use chrono::{Local, NaiveDate, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashSet;
use std::net::Ipv6Addr;

/// Сохранённый сервер и серверы, соединения которых закрыты: они относились к
/// прежним настройкам.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSaveResult {
    pub server: ServerProfile,
    pub invalidated_server_ids: Vec<String>,
}

/// Итог удаления сервера.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerDeleteResult {
    pub invalidated_server_ids: Vec<String>,
    /// `false` — секреты ещё в зашифрованном файле: хранилище заперто, и сотрёт их
    /// следующее отпирание.
    pub secrets_erased: bool,
}

/// Самые длинные заметки, в байтах.
const NOTES_LIMIT: usize = 100_000;

/// Самое длинное поле карточки, в знаках: предостережение стоит над каждым разделом.
const CARD_LIMIT: usize = 500;

/// Отказ базы: в списке осталось то, что было.
pub(crate) fn not_written(error: rusqlite::Error) -> AppError {
    ServerFailure::new(ServerReason::NotWritten, error).into()
}

/// Текст поля без пробелов по краям; пустой — отказ.
fn required(value: &str, field: ServerField) -> Result<String, ServerFailure> {
    match value.trim() {
        "" => Err(ServerFailure::field(ServerReason::Empty, field)),
        value => Ok(value.to_string()),
    }
}

/// Адрес сервера. Кроме обычных бывают адреса IPv6 с названием сетевой карты
/// (`fe80::1%en0`): без него к соседу по сети не подключиться.
pub(crate) fn address(value: &str) -> Result<String, ServerFailure> {
    let value = value.trim();
    let is_scoped = value.split_once('%').is_some_and(|(address, scope)| {
        address.parse::<Ipv6Addr>().is_ok()
            && !scope.is_empty()
            // Мосты и VLAN называют `br-lan`, `eth0.100`.
            && scope
                .chars()
                .all(|sign| sign.is_ascii_alphanumeric() || matches!(sign, '-' | '_' | '.'))
    });
    if is_scoped {
        return Ok(value.to_string());
    }
    host_name::parse(value).map_err(|problem| {
        let reason = match problem {
            HostProblem::Empty => ServerReason::Empty,
            HostProblem::Bad => ServerReason::BadHost,
        };
        ServerFailure::field(reason, ServerField::Host)
    })
}

/// Текст поля, которое можно не заполнять.
fn optional(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Карточка без лишних пробелов или отказ, который называет поле. `today` —
/// нынешний день по календарю этого компьютера.
fn card(draft: &ServerCard, today: NaiveDate) -> Result<ServerCard, ServerFailure> {
    let text = |value: &str, field| match value.trim() {
        value if value.chars().count() > CARD_LIMIT => {
            Err(ServerFailure::field(ServerReason::TooLong, field))
        }
        value => Ok(value.to_string()),
    };
    let checked_on = draft.backup_checked_on.trim();
    if !checked_on.is_empty() {
        let failure = |reason| ServerFailure::field(reason, ServerField::BackupCheckedOn);
        let day = NaiveDate::parse_from_str(checked_on, "%Y-%m-%d")
            // `%Y` принимает и короткую запись, а в базе она должна быть одна.
            .ok()
            .filter(|day| day.to_string() == checked_on)
            .ok_or_else(|| failure(ServerReason::BadDate))?;
        if day > today {
            return Err(failure(ServerReason::FutureDate));
        }
    }
    Ok(ServerCard {
        responsible: text(&draft.responsible, ServerField::Responsible)?,
        hosting: text(&draft.hosting, ServerField::Hosting)?,
        backup_place: text(&draft.backup_place, ServerField::BackupPlace)?,
        backup_checked_on: checked_on.to_string(),
        caution: text(&draft.caution, ServerField::Caution)?,
    })
}

/// Проверяет, что путь через промежуточные серверы кончается и не возвращается к
/// этому же серверу.
fn check_jump(servers: &[ServerProfile], profile: &ServerProfile) -> Result<(), ServerFailure> {
    let mut passed = HashSet::from([profile.id.as_str()]);
    let mut next = profile.jump_host_id.as_deref();
    while let Some(id) = next {
        let failure = |reason| ServerFailure::field(reason, ServerField::JumpHost);
        if !passed.insert(id) {
            return Err(failure(ServerReason::JumpCycle));
        }
        next = servers
            .iter()
            .find(|server| server.id == id)
            .ok_or_else(|| failure(ServerReason::JumpGone))?
            .jump_host_id
            .as_deref();
    }
    Ok(())
}

/// Сервер, каким он станет после сохранения, или отказ, который называет поле.
/// `today` — самый поздний день, которым могли проверить копии.
pub(crate) fn check(
    draft: &ServerDraft,
    servers: &[ServerProfile],
    today: NaiveDate,
) -> Result<ServerProfile, ServerFailure> {
    let existing = servers.iter().find(|server| server.id == draft.id);
    if existing.is_none() && !draft.is_new {
        return Err(ServerFailure::new(ServerReason::Gone, ""));
    }
    // Поля другого способа входа не сохраняются: форма их не показывает.
    let (mut key_path, mut agent_key, mut agent_path) = (None, None, None);
    match draft.auth_method {
        AuthMethod::Password => {}
        AuthMethod::PrivateKey => {
            key_path = Some(required(
                draft.key_path.as_deref().unwrap_or_default(),
                ServerField::KeyPath,
            )?);
        }
        AuthMethod::Agent => {
            // Строка, в которой ключа нет, — то же, что не выбранный ключ.
            agent_key = optional(draft.agent_key.as_deref())
                .filter(|line| ssh_agent::blob_of(line).is_some());
            if agent_key.is_none() {
                return Err(ServerFailure::field(
                    ServerReason::Empty,
                    ServerField::AgentKey,
                ));
            }
            agent_path = optional(draft.agent_path.as_deref());
        }
    }
    if draft.notes.len() > NOTES_LIMIT {
        return Err(ServerFailure::field(
            ServerReason::NotesTooLong,
            ServerField::Notes,
        ));
    }
    let now = Utc::now().to_rfc3339();
    let profile = ServerProfile {
        id: draft.id.clone(),
        name: required(&draft.name, ServerField::Name)?,
        host: address(&draft.host)?,
        username: required(&draft.username, ServerField::Username)?,
        port: u16::try_from(draft.port)
            .ok()
            .filter(|port| *port > 0)
            .ok_or_else(|| ServerFailure::field(ServerReason::BadPort, ServerField::Port))?,
        auth_method: draft.auth_method.clone(),
        key_path,
        agent_key,
        agent_path,
        jump_host_id: optional(draft.jump_host_id.as_deref()),
        group_name: optional(draft.group_name.as_deref()),
        tags: draft
            .tags
            .iter()
            .map(|tag| tag.trim().trim_start_matches('#').to_lowercase())
            .filter(|tag| !tag.is_empty())
            .collect(),
        notes: draft.notes.clone(),
        card: card(&draft.card, today)?,
        favorite: draft.favorite,
        created_at: existing.map_or_else(|| now.clone(), |server| server.created_at.clone()),
        updated_at: now,
        last_connected_at: existing.and_then(|server| server.last_connected_at.clone()),
    };
    check_jump(servers, &profile)?;
    Ok(profile)
}

/// Этот сервер и все, кто подключается через него, в том числе через других.
fn routed_through(servers: &[ServerProfile], server_id: &str) -> Vec<String> {
    let mut affected = vec![server_id.to_string()];
    let mut next = 0;
    while let Some(id) = affected.get(next).cloned() {
        let more = servers
            .iter()
            .filter(|server| server.jump_host_id.as_deref() == Some(id.as_str()))
            .filter(|server| !affected.contains(&server.id))
            .map(|server| server.id.clone())
            .collect::<Vec<_>>();
        affected.extend(more);
        next += 1;
    }
    affected
}

/// Серверы, соединения которых сохранение сделает неверными. Имя, группа, метки,
/// заметки, карточка и пароль sudo ничего не закрывают; секрет другого способа входа — тоже.
fn affected(draft: &ServerDraft, next: &ServerProfile, servers: &[ServerProfile]) -> Vec<String> {
    let Some(old) = servers.iter().find(|server| server.id == next.id) else {
        return Vec::new();
    };
    let kept = match next.auth_method {
        AuthMethod::Password => matches!(draft.secrets.password, SecretChange::Keep),
        AuthMethod::PrivateKey => matches!(draft.secrets.key_passphrase, SecretChange::Keep),
        AuthMethod::Agent => true,
    };
    if kept && ssh::profile_key(old) == ssh::profile_key(next) {
        return Vec::new();
    }
    routed_through(servers, &next.id)
}

/// Серверы, за адресом которых после сохранения может быть другая машина: этот,
/// если у него сменили адрес, порт или промежуточный сервер, и все, кто
/// подключается через него.
fn moved(next: &ServerProfile, servers: &[ServerProfile]) -> Vec<String> {
    let same = servers
        .iter()
        .find(|server| server.id == next.id)
        .is_none_or(|old| SummaryAddress::from(old) == SummaryAddress::from(next));
    if same {
        return Vec::new();
    }
    routed_through(servers, &next.id)
}

/// Забывает собранное на этих серверах: за их адресом может быть другая машина.
fn forget(connection: &Connection, server_ids: &[String]) -> rusqlite::Result<()> {
    server_summaries::forget(connection, server_ids)?;
    messages::forget(connection, server_ids)?;
    records::forget(connection, server_ids)
}

/// Какие серверы останутся без соединений, если сохранить этот черновик. Ничего
/// не меняет; черновик с ошибкой отклоняется так же, как при сохранении.
pub(crate) fn save_effect(store: &Store, draft: &ServerDraft) -> Result<Vec<String>, AppError> {
    let servers = store.list_servers()?;
    let next = check(draft, &servers, Local::now().date_naive())?;
    Ok(affected(draft, &next, &servers))
}

/// Какие серверы останутся без соединений, если удалить этот.
pub(crate) fn delete_effect(store: &Store, server_id: &str) -> Result<Vec<String>, AppError> {
    Ok(routed_through(&store.list_servers()?, server_id))
}

/// Сохраняет сервер вместе с секретами или не меняет ничего. Повтор нового
/// сервера с тем же идентификатором второго не создаёт.
pub(crate) fn save(store: &Store, draft: &ServerDraft) -> Result<ServerSaveResult, AppError> {
    let mut connection = store.connection()?;
    let transaction = connection.transaction().map_err(not_written)?;
    let servers = server_list(&transaction)?;
    let next = check(draft, &servers, Local::now().date_naive())?;
    write(&transaction, &next).map_err(not_written)?;
    forget(&transaction, &moved(&next, &servers)).map_err(not_written)?;
    // Данные для входа другие, и прежний отказ сервера о них ничего не говорит.
    let invalidated_server_ids = affected(draft, &next, &servers);
    visits::forget(&transaction, &invalidated_server_ids).map_err(not_written)?;
    let server = server_by_id(&transaction, &next.id)?
        .ok_or_else(|| AppError::from(ServerFailure::new(ServerReason::Gone, "")))?;

    let source = match &draft.secrets_from {
        Some(source) if draft.is_new => source,
        _ => &draft.id,
    };
    let credentials = store.credentials();
    let undo = credentials.change(&next.id, source, &draft.secrets)?;
    if let Err(error) = transaction.commit() {
        if let Some(Err(undo_error)) = undo.map(|undo| credentials.undo(undo)) {
            eprintln!("Could not restore the secrets of a server: {undo_error}");
        }
        return Err(not_written(error));
    }
    Ok(ServerSaveResult {
        server,
        invalidated_server_ids,
    })
}

/// Меняет только способ входа: берёт его из `next`, а остальное — из настроек,
/// какими они сохранены сейчас. `phrase` — новая фраза ключа; пароли остаются.
///
/// Отказывает, если сервер с тех пор стал другим: вход проверяли не на нём.
pub(crate) fn change_login(
    store: &Store,
    next: &ServerProfile,
    phrase: Option<&Secret>,
) -> Result<ServerSaveResult, AppError> {
    let now = store.get_server(&next.id)?;
    let same_place = SummaryAddress::from(&now) == SummaryAddress::from(next);
    if !same_place || now.username != next.username {
        return Err(ServerFailure::new(ServerReason::Gone, "").into());
    }
    let draft = ServerDraft {
        id: now.id,
        is_new: false,
        name: now.name,
        host: now.host,
        username: now.username,
        port: now.port.into(),
        auth_method: next.auth_method.clone(),
        key_path: next.key_path.clone(),
        agent_key: next.agent_key.clone(),
        agent_path: next.agent_path.clone(),
        jump_host_id: now.jump_host_id,
        group_name: now.group_name,
        tags: now.tags,
        notes: now.notes,
        card: now.card,
        favorite: now.favorite,
        secrets: SecretChanges {
            key_passphrase: phrase.map_or(SecretChange::Keep, |phrase| {
                SecretChange::Set(phrase.clone())
            }),
            ..SecretChanges::default()
        },
        secrets_from: None,
    };
    save(store, &draft)
}

/// Пишет профиль, карточку и заметки. Время последнего подключения у известного сервера не
/// трогает: оно могло измениться, пока форма была открыта.
pub(crate) fn write(connection: &Connection, server: &ServerProfile) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO servers
            (id, name, host, username, port, auth_method, key_path, group_name,
             tags_json, favorite, created_at, updated_at, jump_host_id,
             agent_key, agent_path,
             responsible, hosting, backup_place, backup_checked_on, caution)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                 ?16, ?17, ?18, ?19, ?20)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            host = excluded.host,
            username = excluded.username,
            port = excluded.port,
            auth_method = excluded.auth_method,
            key_path = excluded.key_path,
            group_name = excluded.group_name,
            tags_json = excluded.tags_json,
            favorite = excluded.favorite,
            jump_host_id = excluded.jump_host_id,
            agent_key = excluded.agent_key,
            agent_path = excluded.agent_path,
            responsible = excluded.responsible,
            hosting = excluded.hosting,
            backup_place = excluded.backup_place,
            backup_checked_on = excluded.backup_checked_on,
            caution = excluded.caution,
            updated_at = excluded.updated_at",
        params![
            server.id,
            server.name,
            server.host,
            server.username,
            server.port,
            server.auth_method.word(),
            server.key_path,
            server.group_name,
            serde_json::json!(server.tags).to_string(),
            server.favorite,
            server.created_at,
            server.updated_at,
            server.jump_host_id,
            server.agent_key,
            server.agent_path,
            server.card.responsible,
            server.card.hosting,
            server.card.backup_place,
            server.card.backup_checked_on,
            server.card.caution,
        ],
    )?;
    connection.execute(
        "INSERT INTO server_notes(server_id, notes, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(server_id) DO UPDATE SET notes = excluded.notes, updated_at = excluded.updated_at",
        params![server.id, server.notes, server.updated_at],
    )?;
    Ok(())
}

/// Удаляет сервер. Мастер-пароль не нужен: при запертом хранилище секреты сотрёт
/// следующее отпирание. Те, кто ходил через этот сервер, станут подключаться
/// напрямую, и собранное о них больше не верно.
pub(crate) fn delete(store: &Store, server_id: &str) -> Result<ServerDeleteResult, AppError> {
    let mut connection = store.connection()?;
    let transaction = connection.transaction().map_err(not_written)?;
    let invalidated_server_ids = routed_through(&server_list(&transaction)?, server_id);
    forget(&transaction, &invalidated_server_ids).map_err(not_written)?;
    visits::forget(&transaction, &invalidated_server_ids).map_err(not_written)?;
    transaction
        .execute("DELETE FROM servers WHERE id = ?1", [server_id])
        .map_err(not_written)?;
    transaction.commit().map_err(not_written)?;
    Ok(ServerDeleteResult {
        secrets_erased: store.credentials().remove(server_id),
        invalidated_server_ids,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;
    use crate::credentials::SecretKind;
    use crate::storage::tests::{draft, server, TempStore};
    use serde_json::json;

    /// Поле и причина отказа.
    fn refusal(error: &AppError) -> Option<(ServerReason, Option<ServerField>)> {
        ServerFailure::of(error).map(|failure| (failure.reason, failure.field))
    }

    /// Каждое негодное поле названо, а в базу ничего не попадает.
    #[test]
    fn a_wrong_field_is_named() {
        let temp = TempStore::new();
        let check = |change: fn(&mut ServerDraft)| {
            let mut wrong = draft("web");
            change(&mut wrong);
            refusal(&save(&temp.store, &wrong).unwrap_err()).unwrap()
        };
        let field = |reason, field| (reason, Some(field));
        assert_eq!(
            check(|draft| draft.name = " ".to_string()),
            field(ServerReason::Empty, ServerField::Name)
        );
        assert_eq!(
            check(|draft| draft.host = "root@web".to_string()),
            field(ServerReason::BadHost, ServerField::Host)
        );
        for port in [0, 70_000] {
            let mut wrong = draft("web");
            wrong.port = port;
            assert_eq!(
                refusal(&save(&temp.store, &wrong).unwrap_err()),
                Some(field(ServerReason::BadPort, ServerField::Port))
            );
        }
        assert_eq!(
            check(|draft| draft.key_path = None),
            field(ServerReason::Empty, ServerField::KeyPath)
        );
        for key in [None, Some("ssh-ed25519 AAAA"), Some("not a key")] {
            let mut wrong = draft("web");
            wrong.auth_method = AuthMethod::Agent;
            wrong.agent_key = key.map(str::to_string);
            assert_eq!(
                refusal(&save(&temp.store, &wrong).unwrap_err()),
                Some(field(ServerReason::Empty, ServerField::AgentKey)),
                "{key:?}"
            );
        }
        assert_eq!(
            check(|draft| draft.notes = "a".repeat(NOTES_LIMIT + 1)),
            field(ServerReason::NotesTooLong, ServerField::Notes)
        );
        assert_eq!(
            check(|draft| draft.is_new = false),
            (ServerReason::Gone, None)
        );
        assert!(temp.store.list_servers().unwrap().is_empty());
    }

    /// Карточка сохраняется без лишних пробелов и с любым числом пустых полей.
    #[test]
    fn a_card_is_kept() {
        let temp = TempStore::new();
        let mut draft = draft("web");
        draft.card = ServerCard {
            responsible: " Анна ".to_string(),
            ..ServerCard::default()
        };
        save(&temp.store, &draft).unwrap();
        let kept = || temp.store.get_server(&draft.id).unwrap().card;
        let only_name = ServerCard {
            responsible: "Анна".to_string(),
            ..ServerCard::default()
        };
        assert_eq!(kept(), only_name);
        let full = ServerCard {
            responsible: "Анна".to_string(),
            hosting: "Hetzner, до марта".to_string(),
            backup_place: "S3 acme-backup".to_string(),
            backup_checked_on: "2026-02-28".to_string(),
            caution: "Базу не перезапускать\nбез звонка".to_string(),
        };
        let mut next = draft.clone();
        next.is_new = false;
        next.card = full.clone();
        save(&temp.store, &next).unwrap();
        assert_eq!(kept(), full);
    }

    /// День проверки копий — настоящий и не позже сегодняшнего, а длинный текст
    /// отклонён со своим полем.
    #[test]
    fn a_wrong_card_is_named() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        let on = |day: &str| ServerCard {
            backup_checked_on: day.to_string(),
            ..ServerCard::default()
        };
        for day in ["", "2026-12-27", "2024-02-29"] {
            assert_eq!(card(&on(day), today).unwrap(), on(day), "{day}");
        }
        for (day, reason) in [
            ("2026-12-28", ServerReason::FutureDate),
            ("2025-02-29", ServerReason::BadDate),
            ("27.12.2026", ServerReason::BadDate),
            ("2026-1-5", ServerReason::BadDate),
        ] {
            let failure = card(&on(day), today).unwrap_err();
            assert_eq!(
                (failure.reason, failure.field),
                (reason, Some(ServerField::BackupCheckedOn)),
                "{day}"
            );
        }
        let long = |size| ServerCard {
            caution: "я".repeat(size),
            ..ServerCard::default()
        };
        assert!(card(&long(CARD_LIMIT), today).is_ok());
        let failure = card(&long(CARD_LIMIT + 1), today).unwrap_err();
        assert_eq!(
            (failure.reason, failure.field),
            (ServerReason::TooLong, Some(ServerField::Caution))
        );
    }

    /// Отклонённая карточка не меняет сохранённого сервера.
    #[test]
    fn a_refused_card_leaves_the_server() {
        let temp = TempStore::new();
        let mut draft = draft("web");
        save(&temp.store, &draft).unwrap();
        draft.is_new = false;
        draft.name = "renamed".to_string();
        draft.card.backup_checked_on = "9999-01-01".to_string();
        assert_eq!(
            refusal(&save(&temp.store, &draft).unwrap_err()),
            Some((ServerReason::FutureDate, Some(ServerField::BackupCheckedOn)))
        );
        assert_eq!(temp.store.get_server(&draft.id).unwrap().name, "web");
    }

    /// Адрес IPv6 с сетевой картой остаётся как есть, скобки снимаются.
    #[test]
    fn addresses_are_tidied() {
        for (text, wanted) in [
            (" web.example ", Some("web.example")),
            ("[2001:db8::1]", Some("2001:db8::1")),
            ("fe80::1%en0", Some("fe80::1%en0")),
            ("fe80::1%br-lan", Some("fe80::1%br-lan")),
            ("fe80::1%eth0.100", Some("fe80::1%eth0.100")),
            ("fe80::1%my_net", Some("fe80::1%my_net")),
            ("fe80::1%a b", None),
            ("fe80::1%", None),
            ("web%en0", None),
            ("10.0.0.256", None),
        ] {
            assert_eq!(address(text).ok().as_deref(), wanted, "{text}");
        }
    }

    /// Повтор того же нового сервера не создаёт второго, а правка сохраняет время
    /// создания.
    #[test]
    fn a_repeated_save_makes_no_second_server() {
        let temp = TempStore::new();
        let mut draft = draft("web");
        let first = save(&temp.store, &draft).unwrap().server;
        save(&temp.store, &draft).unwrap();
        draft.is_new = false;
        draft.name = "renamed".to_string();
        let changed = save(&temp.store, &draft).unwrap().server;
        assert_eq!(changed.created_at, first.created_at);
        let names: Vec<String> = temp
            .store
            .list_servers()
            .unwrap()
            .into_iter()
            .map(|server| server.name)
            .collect();
        assert_eq!(names, ["renamed"]);
    }

    /// Незаписанный секрет не оставляет сервера, а повтор создаёт ровно один.
    #[cfg(unix)]
    #[test]
    fn a_failed_vault_leaves_no_server() {
        let temp = TempStore::new();
        let draft = server(json!({
            "name": "web", "host": "web", "username": "root", "port": 22, "password": "login",
        }));
        assert_eq!(
            save(&temp.store, &draft).unwrap_err(),
            AppError::VAULT_MISSING
        );
        temp.store.unlock_credentials("correct horse").unwrap();
        // На месте файла хранилища папка: переименовать на неё новый файл нельзя.
        let vault = temp.vault_path();
        std::fs::create_dir(&vault).unwrap();
        assert!(crate::credential_failure::CredentialFailure::of(
            &save(&temp.store, &draft).unwrap_err()
        )
        .is_some());
        assert!(temp.store.list_servers().unwrap().is_empty());
        std::fs::remove_dir(&vault).unwrap();
        save(&temp.store, &draft).unwrap();
        assert_eq!(temp.store.list_servers().unwrap().len(), 1);
    }

    /// Если база не записана, секреты и сводка остаются прежними.
    #[test]
    fn a_failed_database_restores_the_secrets() {
        let temp = TempStore::new();
        temp.store.unlock_credentials("correct horse").unwrap();
        let mut draft = server(json!({
            "name": "web", "host": "web", "username": "root", "port": 22, "password": "old",
        }));
        let saved = save(&temp.store, &draft).unwrap().server;
        server_summaries::tests::remember(&temp.store, &saved);
        temp.store
            .connection()
            .unwrap()
            .busy_timeout(std::time::Duration::ZERO)
            .unwrap();
        // Чтение, начатое другим соединением, не даёт завершить запись.
        let reader = temp.second_connection();
        reader
            .execute_batch("BEGIN; SELECT * FROM servers;")
            .unwrap();
        draft.secrets = server(json!({ "password": "new" })).secrets;
        draft.name = "renamed".to_string();
        draft.host = "192.0.2.11".to_string();
        draft.is_new = false;
        let error = save(&temp.store, &draft).unwrap_err();
        assert_eq!(refusal(&error), Some((ServerReason::NotWritten, None)));
        drop(reader);
        let secret = temp.store.get_secret(&draft.id, SecretKind::Password);
        assert_eq!(secret.unwrap().unwrap().as_str(), "old");
        assert_eq!(temp.store.get_server(&draft.id).unwrap().name, "web");
        assert_eq!(server_summaries::tests::remembered(&temp.store), [draft.id]);
    }

    /// Соединения закрывает только то, от чего они зависят, и вместе с ними
    /// соединения серверов, которые ходят через этот.
    #[test]
    fn only_a_real_change_affects_connections() {
        let temp = TempStore::new();
        temp.store.unlock_credentials("correct horse").unwrap();
        let mut gate = draft("gate");
        assert!(save_effect(&temp.store, &gate).unwrap().is_empty());
        save(&temp.store, &gate).unwrap();
        let mut inner = draft("inner");
        inner.jump_host_id = Some(gate.id.clone());
        save(&temp.store, &inner).unwrap();
        let mut deep = draft("deep");
        deep.jump_host_id = Some(inner.id.clone());
        save(&temp.store, &deep).unwrap();

        gate.is_new = false;
        gate.name = "other name".to_string();
        gate.notes = "other notes".to_string();
        gate.card.caution = "do not restart".to_string();
        gate.secrets = server(json!({ "sudoPassword": "root", "password": "unused" })).secrets;
        assert!(save_effect(&temp.store, &gate).unwrap().is_empty());
        let saved = save(&temp.store, &gate).unwrap();
        assert!(saved.invalidated_server_ids.is_empty());

        let all = [gate.id.clone(), inner.id.clone(), deep.id.clone()];
        let mut phrase = gate.clone();
        phrase.secrets = server(json!({ "keyPassphrase": "phrase" })).secrets;
        assert_eq!(save_effect(&temp.store, &phrase).unwrap(), all);
        gate.host = "192.0.2.11".to_string();
        assert_eq!(save_effect(&temp.store, &gate).unwrap(), all);
        assert_eq!(
            save(&temp.store, &gate).unwrap().invalidated_server_ids,
            all
        );
        assert_eq!(delete_effect(&temp.store, &inner.id).unwrap(), all[1..]);

        gate.jump_host_id = Some(deep.id.clone());
        assert_eq!(
            refusal(&save(&temp.store, &gate).unwrap_err()),
            Some((ServerReason::JumpCycle, Some(ServerField::JumpHost)))
        );
        gate.jump_host_id = Some("nobody".to_string());
        assert_eq!(
            refusal(&save(&temp.store, &gate).unwrap_err()),
            Some((ServerReason::JumpGone, Some(ServerField::JumpHost)))
        );
    }

    /// Вход через агент хранит ключ и адрес агента, не просит хранилища и не
    /// оставляет полей прежнего способа. Другой ключ или агент закрывают
    /// соединения, а новое имя того же ключа — нет.
    #[cfg(unix)]
    #[test]
    fn a_login_through_an_agent_is_kept() {
        use crate::ssh_agent::{public_line, tests::blob, AgentKey};
        let line = |kind: &str, name: &str| {
            let (blob, name) = (blob(kind), name.to_string());
            Some(public_line(&AgentKey { blob, name }))
        };
        let temp = TempStore::new();
        let mut draft = draft("web");
        draft.auth_method = AuthMethod::Agent;
        draft.agent_key = line("ssh-ed25519", "work");
        draft.agent_path = Some(" ~/agent.sock ".to_string());
        save(&temp.store, &draft).unwrap();
        let kept = temp.store.get_server(&draft.id).unwrap();
        assert_eq!(kept.auth_method, AuthMethod::Agent);
        assert_eq!(kept.agent_key, draft.agent_key);
        assert_eq!(kept.agent_path.as_deref(), Some("~/agent.sock"));
        assert_eq!(kept.key_path, None);

        draft.is_new = false;
        draft.agent_key = line("ssh-ed25519", "home");
        assert!(save_effect(&temp.store, &draft).unwrap().is_empty());
        let mut other = draft.clone();
        other.agent_path = None;
        assert_eq!(
            save_effect(&temp.store, &other).unwrap(),
            [draft.id.clone()]
        );
        other = draft.clone();
        other.agent_key = line("ssh-rsa", "work");
        assert_eq!(
            save_effect(&temp.store, &other).unwrap(),
            [draft.id.clone()]
        );

        draft.auth_method = AuthMethod::PrivateKey;
        let changed = save(&temp.store, &draft).unwrap().server;
        assert_eq!((changed.agent_key, changed.agent_path), (None, None));
    }

    /// Сводка и сообщения остаются, пока за адресом та же машина, и уходят вместе с
    /// собранным на тех, кто подключается через этот сервер. Соседей это не касается.
    #[test]
    fn a_summary_and_messages_are_forgotten_with_the_address() {
        let temp = TempStore::new();
        let store = &temp.store;
        let mut gate = draft("gate");
        let mut inner = draft("inner");
        inner.jump_host_id = Some(gate.id.clone());
        let mut deep = draft("deep");
        deep.jump_host_id = Some(inner.id.clone());
        let other = draft("other");
        for draft in [&gate, &inner, &deep, &other] {
            save(store, draft).unwrap();
        }
        let remember_all = || {
            for server in store.list_servers().unwrap() {
                server_summaries::tests::remember(store, &server);
                messages::tests::remember(store, &server);
            }
        };
        let left = |mut wanted: Vec<&String>| {
            wanted.sort();
            let found = server_summaries::tests::remembered(store);
            assert_eq!(found.iter().collect::<Vec<_>>(), wanted);
            assert_eq!(messages::tests::remembered(store), found);
        };
        let all = || vec![&other.id, &inner.id, &deep.id];

        remember_all();
        gate.is_new = false;
        gate.name = "other name".to_string();
        gate.username = "admin".to_string();
        save(store, &gate).unwrap();
        left([all(), vec![&gate.id]].concat());

        gate.host = "192.0.2.11".to_string();
        save(store, &gate).unwrap();
        left(vec![&other.id]);

        remember_all();
        gate.port = 2222;
        save(store, &gate).unwrap();
        left(vec![&other.id]);

        remember_all();
        inner.is_new = false;
        inner.jump_host_id = Some(other.id.clone());
        save(store, &inner).unwrap();
        left(vec![&gate.id, &other.id]);

        remember_all();
        delete(store, &inner.id).unwrap();
        left(vec![&gate.id, &other.id]);
    }

    /// Удаление не просит мастер-пароль, а секреты стирает следующее отпирание.
    /// Сервер, который ходил через удалённый, остаётся.
    #[test]
    fn a_server_is_deleted_with_a_locked_vault() {
        let temp = TempStore::new();
        temp.store.unlock_credentials("correct horse").unwrap();
        let gate = server(json!({
            "name": "gate", "host": "gate", "username": "root", "port": 22, "password": "login",
        }));
        save(&temp.store, &gate).unwrap();
        let mut inner = draft("inner");
        inner.jump_host_id = Some(gate.id.clone());
        save(&temp.store, &inner).unwrap();
        temp.store.credentials().lock();
        let deleted = delete(&temp.store, &gate.id).unwrap();
        assert!(!deleted.secrets_erased);
        assert_eq!(
            deleted.invalidated_server_ids,
            [gate.id.clone(), inner.id.clone()]
        );
        assert_eq!(temp.store.get_server(&inner.id).unwrap().jump_host_id, None);
        temp.store.unlock_credentials("correct horse").unwrap();
        assert!(!temp.store.credentials().saved(&gate.id).unwrap().password);
        assert!(delete(&temp.store, &inner.id).unwrap().secrets_erased);
    }

    /// Копия получает секреты источника, кроме введённых заново.
    #[test]
    fn a_copy_takes_the_secrets() {
        let temp = TempStore::new();
        temp.store.unlock_credentials("correct horse").unwrap();
        let source = server(json!({
            "name": "web", "host": "web", "username": "root", "port": 22,
            "password": "login", "sudoPassword": "root",
        }));
        save(&temp.store, &source).unwrap();
        let mut copy = server(json!({
            "name": "web 2", "host": "web2", "username": "root", "port": 22, "password": "other",
        }));
        copy.secrets_from = Some(source.id.clone());
        save(&temp.store, &copy).unwrap();
        let secret = |id: &str, kind| {
            let secret = temp.store.get_secret(id, kind).unwrap();
            secret.map(|value| value.to_string())
        };
        assert_eq!(
            secret(&copy.id, SecretKind::Password).as_deref(),
            Some("other")
        );
        assert_eq!(
            secret(&copy.id, SecretKind::SudoPassword).as_deref(),
            Some("root")
        );
        assert_eq!(
            secret(&source.id, SecretKind::Password).as_deref(),
            Some("login")
        );
    }
}
