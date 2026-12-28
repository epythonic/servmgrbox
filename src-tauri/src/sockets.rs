//! Раздел «Порты и соединения»: что на сервере открыто, на каких адресах, чьё
//! оно и кто подключён.
//!
//! Всё берётся из `/proc/net`: он одинаков на любом Linux, читается без root и
//! не режет адреса, как `netstat`. Чужие программы видит только root, поэтому
//! они читаются отдельно и только когда нужны: каждый sudo остаётся в журнале
//! сервера.

use crate::server_call::ServerCall;
use crate::socket_items;
use crate::socket_items::SocketList;
use crate::socket_items::SocketProgram;
use crate::ssh::{with_client, COMMAND_TIMEOUT};
use crate::sudo::RightsGap;
use crate::sudo::{root_gap, RootGap};
use crate::AppError;
use serde::Serialize;

/// Программы открытых портов, прочитанные от root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum SocketOwners {
    Read { programs: Vec<SocketProgram> },
    Unknown { reason: RightsGap, detail: String },
}

/// Открытые порты и соединения вместе с программами, которые видны
/// пользователю соединения.
pub fn list(call: &ServerCall) -> Result<SocketList, AppError> {
    with_client(call, |client, _| {
        socket_items::read(client, COMMAND_TIMEOUT)
    })
}

/// Программы открытых портов глазами root. Недоступность root — не ошибка, а
/// ответ «неизвестно» с причиной.
pub fn owners(call: &ServerCall) -> Result<SocketOwners, AppError> {
    with_client(call, |client, profile| {
        let unknown = |reason, detail| Ok(SocketOwners::Unknown { reason, detail });
        match root_gap(client, profile, &call.store)? {
            Some(RootGap::NeedsRoot(detail)) => return unknown(RightsGap::NeedsRoot, detail),
            Some(RootGap::PasswordMissing) => {
                return unknown(RightsGap::PasswordMissing, String::new())
            }
            Some(RootGap::PasswordRejected) => {
                return unknown(RightsGap::PasswordRejected, String::new())
            }
            None => {}
        }
        Ok(SocketOwners::Read {
            programs: socket_items::owners_as_root(client, profile, &call.store)?,
        })
    })
}

/// Сквозные тесты на настоящих серверах; они и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::process_group::ContainerEngine;
    use crate::remote_write::live_tests::firewall_server_turn;
    use crate::socket_items::{ListenScope, Listener, SocketProtocol};
    use crate::ssh::live_tests::{docker_server, fw_server, systemd_server};

    /// Открытый порт по номеру и адресу.
    fn at<'a>(list: &'a SocketList, port: u16, address: &str) -> &'a Listener {
        list.listeners
            .iter()
            .find(|listener| listener.port == port && listener.address == address)
            .unwrap_or_else(|| panic!("no port {port} on {address}: {:?}", list.listeners))
    }

    /// Debian без `ss` и `netstat`, вход от root: порт SSH, его программа и
    /// само соединение приложения.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_ports_are_read_without_network_tools() {
        let (live, id, _turn) = systemd_server();
        let list = list(&ServerCall::new(&live.store, &id)).unwrap();
        let ssh = at(&list, 22, "0.0.0.0");
        assert_eq!(
            (ssh.protocol, ssh.scope),
            (SocketProtocol::Tcp, ListenScope::All)
        );
        assert_eq!(ssh.owner.name.as_deref(), Some("root"));
        assert!(ssh.total.active >= 1, "{:?}", ssh.total);
        assert_eq!(list.ssh_port, Some(22));
        assert!(list.all_programs);
        let program = list
            .programs
            .iter()
            .find(|program| program.socket == ssh.socket)
            .unwrap();
        assert!(program.name.starts_with("sshd"), "{program:?}");
    }

    /// Alpine: пользователь видит все порты, но не чужие программы; с sudo видны
    /// и они, а отказ назван причиной.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_foreign_programs_need_root() {
        let _turn = firewall_server_turn();
        let (live, root) = fw_server();
        with_client(&ServerCall::new(&live.store, &root), |client, _| {
            client.exec_ok("nc -lk -s 127.0.0.1 -p 5901 -e cat >/dev/null 2>&1 & sleep 1")
        })
        .unwrap();
        let user = live.trusted_server_as(2224, "fwpass").id;
        let seen = list(&ServerCall::new(&live.store, &user)).unwrap();
        let port = at(&seen, 5901, "127.0.0.1");
        assert_eq!(port.scope, ListenScope::Loopback);
        assert_eq!(port.owner.name.as_deref(), Some("root"));
        assert!(!seen.all_programs);
        assert!(seen.programs.iter().all(|one| one.socket != port.socket));
        let SocketOwners::Read { programs } = owners(&ServerCall::new(&live.store, &user)).unwrap()
        else {
            panic!("root is available through sudo");
        };
        let program = programs.iter().find(|one| one.socket == port.socket);
        assert_eq!(program.unwrap().name, "nc");

        let plain = live.trusted_server_as(2224, "cshuser").id;
        assert_eq!(
            list(&ServerCall::new(&live.store, &plain))
                .unwrap()
                .listeners
                .len(),
            seen.listeners.len()
        );
        assert!(matches!(
            owners(&ServerCall::new(&live.store, &plain)).unwrap(),
            SocketOwners::Unknown {
                reason: RightsGap::NeedsRoot,
                ..
            }
        ));
        with_client(&ServerCall::new(&live.store, &root), |client, _| {
            client.exec_ok("pkill -f 'p 590[1]'")
        })
        .unwrap();
        let after = list(&ServerCall::new(&live.store, &user)).unwrap();
        assert!(after.listeners.iter().all(|listener| listener.port != 5901));
    }

    /// Порты контейнеров: опубликованный, доступный только серверу и открытый
    /// контейнером в сети сервера.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_ports_of_containers_are_told() {
        let Some((live, id, _turn)) = docker_server() else {
            return;
        };
        with_client(&ServerCall::new(&live.store, &id), |client, _| {
            client.exec_ok("docker run -d -p 18080:80 -p 127.0.0.1:18081:81 alpine:3 sleep 300 && docker run -d --network host alpine:3 nc -lk -p 9099 -e cat && sleep 2")
        })
        .unwrap();
        let list = list(&ServerCall::new(&live.store, &id)).unwrap();
        for (port, address, inside) in [(18080, "0.0.0.0", 80), (18081, "127.0.0.1", 81)] {
            let container = at(&list, port, address).container.as_ref().unwrap();
            assert_eq!(container.engine, ContainerEngine::Docker);
            assert_eq!(container.port, Some(inside));
            assert!(container.address.is_some());
        }
        let host = list
            .listeners
            .iter()
            .find(|listener| listener.port == 9099)
            .unwrap();
        let program = list
            .programs
            .iter()
            .find(|program| program.socket == host.socket)
            .unwrap();
        assert_eq!(program.name, "nc");
        assert!(program.container.as_ref().unwrap().id.is_some());
        assert_eq!(at(&list, 22, "0.0.0.0").container, None);
    }
}
