//! Визит обхода: подключиться к одному серверу, прочитать всю опись и отключиться.
//!
//! Вопросов визит не задаёт и за пользователя не решает: незнакомый ключ, запертое
//! хранилище и отклонённый вход — это итоги, а не ошибки, на которые интерфейс
//! открыл бы окно. Сервер, который пользователь уже открыл, читается по его
//! соединению.

use super::records::{self, Reading};
use super::{read_on, visits};
use crate::credentials::SecretKind;
use crate::models::{
    AuthMethod, InventoryGap, InventoryPart, InventoryRecord, ServerProfile, VisitOutcome,
    VisitPlan,
};
use crate::ssh::visit::{self, VisitEnd, VisitWatch};
use crate::ssh::{error_text, sanitize_remote_message, ConnectionFailure, OPERATION_CANCELLED};
use crate::storage::Store;
use chrono::Utc;
use std::time::Duration;

/// Срок визита. Он короче обещанной минуты: попытка соединения, начатая в
/// последний миг, длится ещё до двенадцати секунд, и прервать её нельзя.
const VISIT_LIMIT: Duration = Duration::from_secs(48);

/// Все части описи в том порядке, в котором их читают.
const PARTS: [InventoryPart; 5] = [
    InventoryPart::System,
    InventoryPart::Sites,
    InventoryPart::Containers,
    InventoryPart::Services,
    InventoryPart::Ports,
];

/// Начало ошибок о мастер-пароле.
const VAULT_MARKER: &str = "MASTER_PASSWORD_";

/// Что известно об обходе заранее, по серверу. Ничего не подключает. С `secrets`
/// проверяет, что секреты для входа доступны: ошибка — просьба отпереть хранилище,
/// и возникает она, только если они кому-то нужны.
pub(crate) fn plan(store: &Store, secrets: bool) -> Result<Vec<VisitPlan>, String> {
    let servers = store.list_servers()?;
    let rejected = visits::rejected(store)?;
    servers
        .iter()
        .map(|server| {
            let way = visits::way(&servers, &server.id);
            let open = visit::is_open(server);
            let rejected_by = way
                .iter()
                .find(|passed| !open && rejected.contains(&passed.id))
                .map(|passed| passed.id.clone());
            if secrets && !open && rejected_by.is_none() {
                for passed in &way {
                    look_for_secret(store, passed)?;
                }
            }
            Ok(VisitPlan {
                server_id: server.id.clone(),
                way: way.iter().map(|passed| passed.id.clone()).collect(),
                open,
                agent: !open
                    && way
                        .iter()
                        .any(|passed| passed.auth_method == AuthMethod::Agent),
                rejected_by,
            })
        })
        .collect()
}

/// Доступен ли секрет, с которым входят на сервер. Нет секрета — не ошибка: о нём
/// скажет сам визит.
fn look_for_secret(store: &Store, server: &ServerProfile) -> Result<(), String> {
    let kind = match server.auth_method {
        AuthMethod::Password => SecretKind::Password,
        AuthMethod::PrivateKey => SecretKind::KeyPassphrase,
        AuthMethod::Agent => return Ok(()),
    };
    store.get_secret(&server.id, kind).map(|_| ())
}

/// Обновляет опись одного сервера за отведённый срок и запоминает неудачу.
/// Ошибка — только отмена и сбой базы.
///
/// `open` — в плане сервер был открыт. Тогда новый вход не начинается, даже если
/// соединение пропало: обход считал, что входить не придётся, и ни агента, ни
/// промежуточный сервер для этого визита не занимал.
pub(crate) fn visit(
    store: &Store,
    server_id: &str,
    open: bool,
    operation_id: Option<&str>,
) -> Result<VisitOutcome, String> {
    visit_within(store, server_id, open, operation_id, VISIT_LIMIT)
}

/// То же с произвольным сроком: тесту не нужна целая минута.
pub(super) fn visit_within(
    store: &Store,
    server_id: &str,
    open: bool,
    operation_id: Option<&str>,
    limit: Duration,
) -> Result<VisitOutcome, String> {
    let watch = VisitWatch::start(operation_id, limit);
    let servers = store.list_servers()?;
    let way = visits::way(&servers, server_id);
    let Some(profile) = way.first() else {
        return Err("That server no longer exists".to_string());
    };
    let before = visits::stamp(&way);
    let reader = Reader {
        store,
        profile,
        watch: &watch,
        from: records::route(&*store.connection()?, server_id)?,
    };
    let outcome = match reader.over_open_connection()? {
        Some(records) => VisitOutcome::Read { records },
        None if open => VisitOutcome::Disconnected,
        None => call(&reader, &way)?,
    };
    visits::remember(
        store,
        server_id,
        &before,
        &outcome,
        Utc::now().timestamp_millis(),
    )?;
    Ok(outcome)
}

/// Подключается сам, читает и отключается. Сервер, который уже отклонил вход, не
/// тревожит.
fn call(reader: &Reader<'_>, way: &[&ServerProfile]) -> Result<VisitOutcome, String> {
    let rejected = visits::rejected(reader.store)?;
    if let Some(by) = way.iter().find(|passed| rejected.contains(&passed.id)) {
        return Ok(VisitOutcome::RejectedBefore {
            server_id: by.id.clone(),
        });
    }
    // До подключения: брошенный на полпути вход сервер мог бы посчитать неудачей.
    let ready = way
        .iter()
        .try_for_each(|passed| look_for_secret(reader.store, passed));
    let connected =
        ready.and_then(|()| visit::connect_for_visit(reader.profile, reader.store, reader.watch));
    let mut client = match connected {
        Ok(client) => client,
        Err(error) => return failed(reader, error),
    };
    let records = reader.read_all(|part| {
        Some(read_on(
            &mut client,
            reader.profile,
            reader.store,
            part,
            false,
        ))
    });
    let _ = client.disconnect();
    Ok(VisitOutcome::Read {
        records: records?.unwrap_or_default(),
    })
}

/// Итог визита, который не дошёл до чтения.
fn failed(reader: &Reader<'_>, error: String) -> Result<VisitOutcome, String> {
    let failure = ConnectionFailure::parse(&error);
    // Отказ, который сервер засчитал, важнее остановки и срока: о нём нужно помнить.
    if let Some(failure) = failure.clone().filter(|failure| failure.counted) {
        return Ok(VisitOutcome::Failed { failure });
    }
    match reader.watch.ended() {
        Some(VisitEnd::Cancelled) => return Err(OPERATION_CANCELLED.to_string()),
        Some(VisitEnd::Expired) => {
            let failure = visit::too_slow(reader.profile);
            return Ok(VisitOutcome::Failed { failure });
        }
        None => {}
    }
    if let Some(question) = visit::host_key_question(&error) {
        return Ok(VisitOutcome::HostKey {
            server_id: question.server_id,
            changed: question.changed,
        });
    }
    if error.starts_with(VAULT_MARKER) {
        return Ok(VisitOutcome::VaultLocked);
    }
    Ok(match failure {
        Some(failure) => VisitOutcome::Failed { failure },
        None => VisitOutcome::Broken {
            detail: sanitize_remote_message(error.trim()),
        },
    })
}

/// Чтение описи одного сервера за один визит.
struct Reader<'a> {
    store: &'a Store,
    profile: &'a ServerProfile,
    watch: &'a VisitWatch,
    /// Путь к серверу до чтения: сменился — прочитанное не пишется.
    from: Vec<crate::models::SummaryAddress>,
}

impl Reader<'_> {
    /// Читает по соединению, которое открыл пользователь. `None` — его нет.
    fn over_open_connection(&self) -> Result<Option<Vec<InventoryRecord>>, String> {
        self.read_all(|part| {
            visit::with_open_client(self.profile, self.watch, |client| {
                read_on(client, self.profile, self.store, part, false)
            })
        })
    }

    /// Читает и сразу записывает часть за частью: остановка обхода прочитанного не
    /// теряет. `read` отвечает `None`, если читать не по чему; в самом начале это
    /// ответ всего чтения.
    fn read_all(
        &self,
        mut read: impl FnMut(InventoryPart) -> Option<Result<Reading, String>>,
    ) -> Result<Option<Vec<InventoryRecord>>, String> {
        let mut records = Vec::new();
        for (index, part) in PARTS.into_iter().enumerate() {
            let unread = |detail: &str| Reading::Unread(InventoryGap::Failed, detail.to_string());
            let answer = match self.watch.ended() {
                Some(_) => Some(Err(OPERATION_CANCELLED.to_string())),
                None => read(part),
            };
            let reading = match (answer, self.watch.ended()) {
                (_, Some(VisitEnd::Cancelled)) => return Err(OPERATION_CANCELLED.to_string()),
                (None, None) if index == 0 => return Ok(None),
                (Some(Ok(reading)), _) => reading,
                (_, Some(VisitEnd::Expired)) => unread("The visit ran out of time"),
                (None, None) => unread("The connection is lost"),
                (Some(Err(error)), None) => {
                    unread(&sanitize_remote_message(error_text(&error).trim()))
                }
            };
            let now = Utc::now().timestamp_millis();
            records.extend(records::save(
                self.store,
                &self.profile.id,
                &self.from,
                part,
                false,
                reading,
                now,
            )?);
        }
        Ok(Some(records))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::{draft, save as save_server, TempStore};
    use serde_json::json;

    /// План называет путь, агента и то, кому нужно хранилище; если секреты нужны
    /// только серверу с агентом, мастер-пароля не просят.
    #[test]
    fn the_plan_asks_for_the_vault_only_when_it_is_needed() {
        let temp = TempStore::new();
        temp.store.unlock_credentials("long enough").unwrap();
        let mut gate = draft("gate");
        gate.auth_method = AuthMethod::Agent;
        gate.agent_key = Some(
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f k"
                .to_string(),
        );
        save_server(&temp.store, &gate);
        let store = temp.reopen();
        let plans = plan(&store, true).unwrap();
        assert!(plans[0].agent && !plans[0].open && plans[0].rejected_by.is_none());

        let mut inner = draft("inner");
        inner.jump_host_id = Some(gate.id.clone());
        inner.secrets.password =
            serde_json::from_value(json!({ "kind": "set", "value": "secret" })).unwrap();
        temp.store.unlock_credentials("long enough").unwrap();
        save_server(&temp.store, &inner);
        let store = temp.reopen();
        let plans = plan(&store, false).unwrap();
        let of_inner = plans
            .iter()
            .find(|plan| plan.server_id == inner.id)
            .unwrap();
        assert_eq!(of_inner.way, [inner.id.clone(), gate.id.clone()]);
        assert!(of_inner.agent);
        assert!(plan(&store, true).unwrap_err().starts_with(VAULT_MARKER));
        // Запертое хранилище — итог, а не ошибка, и сервер при этом не тревожат.
        assert_eq!(
            visit(&store, &inner.id, false, None).unwrap(),
            VisitOutcome::VaultLocked
        );
    }
}
