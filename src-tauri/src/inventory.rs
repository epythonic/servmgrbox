//! Опись сервера: система, контейнеры, службы, порты и сайты. По ней серверы ищут
//! и вспоминают, что на них стоит, поэтому она хранится в базе приложения и видна
//! без подключения.
//!
//! Только читает. Сама от root ничего не выполняет: каждый sudo остаётся в журнале
//! сервера, а чего без root не узнать, то названо непрочитанным. От root читает
//! только по просьбе пользователя. Из прочитанного хранится самое нужное:
//! переменные контейнеров, метки, командные строки и содержимое настроек до базы
//! не доходят.

#[cfg(test)]
mod live_tests;
pub(crate) mod records;
mod sites;
pub(crate) mod visit;
pub(crate) mod visits;

use crate::container_items;
use crate::container_runtime;
use crate::models::{
    ActiveState, Autostart, InventoryContainer, InventoryContent, InventoryGap, InventoryPart,
    InventoryPort, InventoryRecord, InventoryService, ServerProfile, ServiceUnit, SocketList,
};
use crate::script_output::new_mark;
use crate::socket_items;
use crate::ssh::{
    detect_capabilities, is_control_error, sanitize_remote_message, with_client, SshClient,
};
use crate::storage::Store;
use crate::sudo::{self, RootGap};
use crate::unit_list;
use chrono::Utc;
use records::Reading;
use std::time::Duration;

/// Скрипт имён сайтов; его же проверяют сценарии в `scripts/access/`.
const SITES_SCRIPT: &str = include_str!("scripts/site_names.sh");
/// Предел вывода скрипта сайтов.
const SITES_LIMIT_BYTES: usize = 1024 * 1024;
/// Сколько записей одной части хранить; сверх этого часть помечена неполной.
const ITEM_LIMIT: usize = 500;
/// Сколько ждать ответа, если вывода нет. Опись занимает соединение экранов, и
/// пользователь не должен ждать её дольше.
const PATIENCE: Duration = Duration::from_secs(10);

/// Читает часть описи и запоминает её. Неудача самой части — тоже ответ: прежние
/// сведения остаются, а рядом стоит причина. Ошибка — нет соединения, отмена или
/// вопрос пользователю. `None` — сервер тем временем сменил адрес или удалён.
///
/// `as_root` ставит только просьба пользователя.
pub(crate) fn read_part(
    store: &Store,
    server_id: &str,
    part: InventoryPart,
    as_root: bool,
    operation_id: Option<&str>,
) -> Result<Option<InventoryRecord>, String> {
    // Путь запоминается до чтения: сменится он за это время — запись не нужна.
    let from = records::route(&*store.connection()?, server_id)?;
    let reading = with_client(
        store,
        server_id,
        operation_id,
        |client, profile| match read_on(client, profile, store, part, as_root) {
            Err(error) if !is_control_error(&error) => Ok(Reading::Unread(
                InventoryGap::Failed,
                sanitize_remote_message(error.trim()),
            )),
            answer => answer,
        },
    )?;
    let now = Utc::now().timestamp_millis();
    records::save(store, server_id, &from, part, as_root, reading, now)
}

/// Читает часть описи по взятому соединению.
fn read_on(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    part: InventoryPart,
    as_root: bool,
) -> Result<Reading, String> {
    if as_root {
        if let Some(gap) = sudo::root_gap(client, profile, store)? {
            let (gap, detail) = match gap {
                RootGap::NeedsRoot(detail) => (InventoryGap::NeedsRoot, detail),
                RootGap::PasswordMissing => (InventoryGap::PasswordMissing, String::new()),
                RootGap::PasswordRejected => (InventoryGap::PasswordRejected, String::new()),
            };
            return Ok(Reading::Unread(gap, sanitize_remote_message(detail.trim())));
        }
    }
    match part {
        InventoryPart::System => {
            let found = detect_capabilities(client)?;
            Ok(whole(InventoryContent::System {
                distro: found.distro,
                architecture: found.architecture,
            }))
        }
        InventoryPart::Containers => containers(client, profile, store, as_root),
        InventoryPart::Services => Ok(services(unit_list::read(client, &[], PATIENCE)?)),
        InventoryPart::Ports => Ok(ports(if as_root {
            socket_items::read_as_root(client, profile, store)?
        } else {
            socket_items::read(client, PATIENCE)?
        })),
        InventoryPart::Sites => {
            let mark = new_mark();
            let output = if as_root {
                sudo::execute_privileged_posix_script_bounded(
                    client,
                    profile,
                    store,
                    SITES_SCRIPT,
                    &[&mark],
                    SITES_LIMIT_BYTES,
                )?
            } else {
                client.exec_posix_script_bounded_with_timeout(
                    SITES_SCRIPT,
                    &[&mark],
                    SITES_LIMIT_BYTES,
                    PATIENCE,
                )?
            };
            let (mut content, mut complete) = sites::parse(&output, &mark)?;
            if let InventoryContent::Sites { items, .. } = &mut content {
                complete &= fit(items);
            }
            Ok(Reading::Read { content, complete })
        }
    }
}

/// Часть, прочитанная целиком.
fn whole(content: InventoryContent) -> Reading {
    Reading::Read {
        content,
        complete: true,
    }
}

/// Оставляет столько записей, сколько хранится; `false` — были и другие.
fn fit<T>(items: &mut Vec<T>) -> bool {
    let fits = items.len() <= ITEM_LIMIT;
    items.truncate(ITEM_LIMIT);
    fits
}

/// Контейнеры с их проектами и именами сайтов из правил Traefik.
fn containers(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    as_root: bool,
) -> Result<Reading, String> {
    let capabilities = detect_capabilities(client)?;
    if !capabilities.docker && !capabilities.podman {
        return Ok(whole(InventoryContent::Containers { items: None }));
    }
    let runtime = match container_runtime::find(client)? {
        Ok(runtime) if runtime.as_root && !as_root => {
            return Ok(Reading::Unread(InventoryGap::NeedsRoot, String::new()))
        }
        Ok(runtime) => runtime,
        Err(reasons) => {
            return Ok(Reading::Unread(
                InventoryGap::Failed,
                sanitize_remote_message(&reasons),
            ))
        }
    };
    let (found, mut complete) =
        container_items::labeled_containers(client, profile, store, &runtime, PATIENCE)?;
    let mut items: Vec<_> = found
        .into_iter()
        .map(|(container, labels)| InventoryContainer {
            sites: sites::traefik_names(&labels),
            name: container.name,
            image: container.image,
            state: container.state,
            project: container.project,
        })
        .collect();
    items.sort_by(|one, other| one.name.cmp(&other.name));
    complete &= fit(&mut items);
    Ok(Reading::Read {
        content: InventoryContent::Containers { items: Some(items) },
        complete,
    })
}

/// Стоит ли служба описи: работает, упала или запустится вместе с сервером.
fn is_worth_keeping(unit: &ServiceUnit) -> bool {
    !matches!(unit.active, ActiveState::Inactive | ActiveState::Other)
        || matches!(
            unit.autostart,
            Some(Autostart::Enabled | Autostart::Runtime)
        )
}

/// Службы описи; без systemd их список неизвестен, и это сказано.
fn services(list: Option<crate::models::ServiceList>) -> Reading {
    let Some(list) = list else {
        return whole(InventoryContent::Services { items: None });
    };
    // Упавшие стоят первыми, поэтому предел их не отрежет.
    let mut items: Vec<_> = list
        .units
        .into_iter()
        .filter(is_worth_keeping)
        .map(|unit| InventoryService {
            name: unit.name,
            active: unit.active,
            autostart: unit.autostart,
        })
        .collect();
    let complete = fit(&mut items) && !list.truncated;
    Reading::Read {
        content: InventoryContent::Services { items: Some(items) },
        complete,
    }
}

/// Открытые порты с тем, чьи они. Соединения и адреса клиентов не хранятся.
fn ports(list: SocketList) -> Reading {
    let programs = list.programs;
    let mut items: Vec<InventoryPort> = Vec::new();
    for listener in list.listeners {
        let program = programs
            .iter()
            .find(|program| program.socket == listener.socket);
        let port = InventoryPort {
            port: listener.port,
            protocol: listener.protocol,
            address: listener.address,
            program: program.map(|program| program.name.clone()),
            unit: listener
                .unit
                .or_else(|| program.and_then(|program| program.unit.clone()))
                .map(|unit| unit.name),
            engine: listener
                .container
                .or_else(|| program.and_then(|program| program.container.clone()))
                .map(|container| container.engine),
            program_read_at: None,
        };
        // Несколько сокетов одной программы на одном адресе — один порт.
        if !items.contains(&port) {
            items.push(port);
        }
    }
    let complete = fit(&mut items);
    Reading::Read {
        content: InventoryContent::Ports { items },
        complete,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        ContainerEngine, ListenScope, Listener, LoadState, ServiceList, SocketContainer,
        SocketCount, SocketOwner, SocketProgram, SocketProtocol, SystemdUnit,
    };

    /// Служба с этим состоянием и автозапуском.
    fn unit(name: &str, active: ActiveState, autostart: Option<Autostart>) -> ServiceUnit {
        ServiceUnit {
            name: name.to_string(),
            description: None,
            load: LoadState::Loaded,
            active,
            sub: String::new(),
            autostart,
            autostart_raw: None,
            guards_access: false,
        }
    }

    /// Содержимое прочитанной части и её полнота.
    fn read(reading: Reading) -> (InventoryContent, bool) {
        match reading {
            Reading::Read { content, complete } => (content, complete),
            Reading::Unread(gap, detail) => panic!("{gap:?} {detail}"),
        }
    }

    /// В опись идут службы, которые работают, упали или запустятся сами;
    /// остановленная без автозапуска — нет. Лишнее сверх предела названо.
    #[test]
    fn only_services_that_matter_are_kept() {
        let units = vec![
            unit("bad.service", ActiveState::Failed, None),
            unit(
                "db.service",
                ActiveState::Active,
                Some(Autostart::Unmanaged),
            ),
            unit(
                "off.service",
                ActiveState::Inactive,
                Some(Autostart::Disabled),
            ),
            unit(
                "once.service",
                ActiveState::Inactive,
                Some(Autostart::Enabled),
            ),
        ];
        let list = |units, truncated| Some(ServiceList { units, truncated });
        let (content, complete) = read(services(list(units, false)));
        let InventoryContent::Services { items: Some(items) } = content else {
            panic!("{content:?}");
        };
        let names: Vec<_> = items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["bad.service", "db.service", "once.service"]);
        assert!(complete);

        let many = (0..=ITEM_LIMIT)
            .map(|number| unit(&format!("{number}.service"), ActiveState::Active, None))
            .collect();
        let (content, complete) = read(services(list(many, false)));
        assert!(!complete);
        assert!(
            matches!(content, InventoryContent::Services { items: Some(items) } if items.len() == ITEM_LIMIT)
        );
        assert_eq!(
            read(services(None)),
            (InventoryContent::Services { items: None }, true)
        );
    }

    /// Порт получает программу, службу и контейнер откуда они известны, а
    /// повторы одного порта складываются.
    #[test]
    fn a_port_is_told_with_its_owner() {
        let listener = |port, socket: &str| Listener {
            protocol: SocketProtocol::Tcp,
            address: "0.0.0.0".to_string(),
            port,
            scope: ListenScope::All,
            also_ipv4: Some(false),
            socket: socket.to_string(),
            owner: SocketOwner { id: 0, name: None },
            unit: None,
            container: None,
            total: SocketCount::default(),
            peers: Vec::new(),
        };
        let program = |socket: &str| SocketProgram {
            socket: socket.to_string(),
            name: "nginx".to_string(),
            pids: vec![7],
            unit: Some(SystemdUnit {
                name: "nginx.service".to_string(),
                user: false,
            }),
            container: None,
        };
        let published = Listener {
            container: Some(SocketContainer {
                engine: ContainerEngine::Docker,
                id: None,
                address: None,
                port: Some(80),
            }),
            ..listener(8080, "3")
        };
        let (content, complete) = read(ports(SocketList {
            listeners: vec![listener(80, "1"), listener(80, "2"), published],
            outgoing: Vec::new(),
            outgoing_total: SocketCount::default(),
            programs: vec![program("1"), program("2")],
            all_programs: false,
            ssh_port: None,
        }));
        assert!(complete);
        let InventoryContent::Ports { items } = content else {
            panic!("{content:?}");
        };
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[0].program.as_deref(), items[0].unit.as_deref()),
            (Some("nginx"), Some("nginx.service"))
        );
        assert_eq!(
            (&items[1].program, items[1].engine),
            (&None, Some(ContainerEngine::Docker))
        );
    }
}
