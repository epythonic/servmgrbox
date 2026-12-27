//! Сверка файла со списком на этом компьютере: какие серверы новые, какие уже
//! есть и какие загрузить нельзя. Ничего не меняет.

use super::FileServer;
use crate::models::{ServerDraft, ServerProfile};
use crate::server_failure::{ServerFailure, ServerField, ServerReason};
use crate::servers;
use chrono::NaiveDate;
use std::collections::HashMap;
use std::path::Path;
use uuid::Uuid;

/// Что будет с сервером из файла.
#[derive(Debug)]
pub(super) enum Outcome {
    /// Нового ещё нет; таким он станет.
    New(Box<ServerProfile>),
    /// Такой уже есть; его номер на этом компьютере.
    Known(String),
    /// Загрузить нельзя.
    Refused(ServerFailure),
}

/// Список на этом компьютере, с которым сверяют файл.
pub(super) struct Here<'a> {
    pub servers: &'a [ServerProfile],
    /// Номер, под которым сервер знают файлы, по его собственному номеру; только у
    /// загруженных серверов.
    pub shared: &'a HashMap<String, String>,
    /// Домашняя папка: пути к ключам сравниваются так, как записаны в файле.
    pub home: Option<&'a Path>,
}

/// Итог сверки.
pub(super) struct Plan {
    /// Что будет с каждым сервером, в порядке файла.
    pub outcomes: Vec<Outcome>,
    /// Новые серверы в порядке записи: промежуточный раньше тех, кто за ним.
    pub order: Vec<usize>,
}

impl Here<'_> {
    /// Сервер, загруженный из этого же списка или выгруженный отсюда.
    fn by_id(&self, id: &str) -> Option<&ServerProfile> {
        self.servers.iter().find(|server| {
            server.id == id
                || self
                    .shared
                    .get(&server.id)
                    .is_some_and(|shared| shared == id)
        })
    }

    /// Сервер с теми же адресом, портом, пользователем и промежуточным: его завели
    /// здесь вручную.
    fn by_address(&self, file: &FileServer, jump: Option<&str>) -> Option<&ServerProfile> {
        let host = servers::address(&file.host).ok()?;
        self.servers.iter().find(|server| {
            server.host.eq_ignore_ascii_case(&host)
                && u32::from(server.port) == file.port
                && server.username == file.username.trim()
                && server.jump_host_id.as_deref() == jump
        })
    }
}

/// Решает, что будет с каждым сервером файла. День проверки копий не может быть позже
/// `today`.
pub(super) fn plan(file: &[FileServer], here: &Here<'_>, today: NaiveDate) -> Plan {
    let places: HashMap<&str, usize> = file
        .iter()
        .enumerate()
        .map(|(place, server)| (server.id.as_str(), place))
        .collect();
    let mut outcomes: Vec<Option<Outcome>> = file
        .iter()
        .map(|server| {
            here.by_id(&server.id)
                .map(|known| Outcome::Known(known.id.clone()))
        })
        .collect();
    // Проверка нового сервера ищет его промежуточный и среди тех, что идут с ним.
    let mut servers = here.servers.to_vec();
    let mut order = Vec::new();
    for start in 0..file.len() {
        // Путь к промежуточным, о которых ещё не решено. Без рекурсии: длину цепочки
        // задаёт файл.
        let mut chain: Vec<usize> = Vec::new();
        let mut next = Some(start);
        while let Some(place) = next.filter(|place| outcomes[*place].is_none()) {
            if let Some(from) = chain.iter().position(|passed| *passed == place) {
                for passed in chain.drain(from..) {
                    outcomes[passed] = Some(Outcome::Refused(jump(ServerReason::JumpCycle)));
                }
                break;
            }
            chain.push(place);
            next = file[place]
                .jump_host
                .as_deref()
                .and_then(|id| places.get(id).copied());
        }
        while let Some(place) = chain.pop() {
            let server = &file[place];
            let through = match server.jump_host.as_deref() {
                None => Ok(None),
                Some(id) => match places.get(id).and_then(|place| outcomes[*place].as_ref()) {
                    None => Err(jump(ServerReason::JumpGone)),
                    Some(Outcome::Refused(_)) => Err(jump(ServerReason::JumpRefused)),
                    Some(Outcome::Known(id)) => Ok(Some(id.clone())),
                    Some(Outcome::New(profile)) => Ok(Some(profile.id.clone())),
                },
            };
            let outcome = through.and_then(|through| {
                if let Some(known) = here.by_address(server, through.as_deref()) {
                    return Ok(Outcome::Known(known.id.clone()));
                }
                servers::check(&draft(server, through), &servers, today)
                    .map(|profile| Outcome::New(Box::new(profile)))
            });
            if let Ok(Outcome::New(profile)) = &outcome {
                servers.push((**profile).clone());
                order.push(place);
            }
            outcomes[place] = Some(outcome.unwrap_or_else(Outcome::Refused));
        }
    }
    Plan {
        // Обход начинался с каждого сервера, поэтому решено о каждом.
        outcomes: outcomes.into_iter().flatten().collect(),
        order,
    }
}

/// Отказ из-за промежуточного сервера.
fn jump(reason: ServerReason) -> ServerFailure {
    ServerFailure::field(reason, ServerField::JumpHost)
}

/// Сервер из файла в виде заполненной формы. Собственный номер всегда новый: под
/// номером из файла в запертом хранилище мог остаться пароль удалённого сервера.
fn draft(server: &FileServer, jump_host_id: Option<String>) -> ServerDraft {
    ServerDraft {
        id: Uuid::new_v4().to_string(),
        is_new: true,
        name: server.name.clone(),
        host: server.host.clone(),
        username: server.username.clone(),
        port: server.port,
        auth_method: server.auth_method.clone(),
        key_path: server.key_path.clone(),
        agent_key: server.agent_key.clone(),
        agent_path: server.agent_path.clone(),
        jump_host_id,
        group_name: server.group.clone(),
        tags: server.tags.clone(),
        notes: server.notes.clone(),
        card: server.card.clone(),
        favorite: false,
        secrets: Default::default(),
        secrets_from: None,
    }
}

/// Отличается ли имеющийся сервер от того, что о нём сказано в файле.
pub(super) fn differs(place: usize, file: &[FileServer], plan: &Plan, here: &Here<'_>) -> bool {
    let Some(Outcome::Known(id)) = plan.outcomes.get(place) else {
        return false;
    };
    let Some(known) = here.servers.iter().find(|server| server.id == *id) else {
        return false;
    };
    let server = &file[place];
    // Промежуточный в файле назван чужим номером: сравнивают сервер, которым он стал.
    let same_jump = match (server.jump_host.as_deref(), known.jump_host_id.as_deref()) {
        (None, None) => true,
        (Some(theirs), Some(ours)) => file
            .iter()
            .position(|server| server.id == theirs)
            .is_some_and(|place| matches!(&plan.outcomes[place], Outcome::Known(id) if id == ours)),
        _ => false,
    };
    let ours = FileServer {
        id: server.id.clone(),
        jump_host: server.jump_host.clone(),
        ..FileServer::of(known, here.shared, here.home)
    };
    !same_jump || ours != *server
}
