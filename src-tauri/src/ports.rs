//! Раздел «Сеть»: открытые порты и соединения сервера.

use crate::models::*;
use crate::paging::{page, page_limit};
use crate::ssh::{detect_capabilities, with_client};
use crate::storage::Store;

/// Страница открытых портов и соединений через `ss` или `netstat`. Чужие процессы
/// без root не видны.
pub fn ports(
    store: &Store,
    server_id: &str,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<Page<PortInfo>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let capabilities = detect_capabilities(client)?;
        let limit = page_limit(limit);
        let end = offset.saturating_add(limit).saturating_add(1);
        let (output, parser) = match capabilities.network_tool.as_deref() {
            Some("ss") => {
                let start = offset.saturating_add(1);
                (
                    client
                        .exec(&format!(
                            "ss -H -tunap 2>/dev/null | sed -n '{start},{end}p'"
                        ))?
                        .stdout,
                    parse_ss_ports as fn(&str) -> Vec<PortInfo>,
                )
            }
            Some("netstat") => {
                let start = offset.saturating_add(3);
                let end = end.saturating_add(2);
                (
                    client
                        .exec(&format!(
                            "netstat -tunap 2>/dev/null | sed -n '{start},{end}p'"
                        ))?
                        .stdout,
                    parse_netstat_ports as fn(&str) -> Vec<PortInfo>,
                )
            }
            Some(tool) => return Err(format!("Unsupported network tool: {tool}")),
            None => {
                return Err(
                    "No supported network socket tool is available on this server".to_string(),
                )
            }
        };
        Ok(page(parser(&output), limit))
    })
}

/// Читает вывод `ss -H -tunap`.
fn parse_ss_ports(value: &str) -> Vec<PortInfo> {
    value
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 5 {
                return None;
            }
            let process = fields
                .get(6..)
                .map(|items| items.join(" "))
                .unwrap_or_default();
            let pid = process
                .split("pid=")
                .nth(1)
                .and_then(|value| {
                    value
                        .split(|character: char| !character.is_ascii_digit())
                        .next()
                })
                .and_then(|value| value.parse().ok());
            Some(PortInfo {
                protocol: fields[0].to_string(),
                state: fields[1].to_string(),
                local_address: fields[4.min(fields.len() - 1)].to_string(),
                remote_address: fields[5.min(fields.len() - 1)].to_string(),
                process,
                pid,
            })
        })
        .collect()
}

/// Читает вывод `netstat -tunap`. У UDP состояния нет.
fn parse_netstat_ports(value: &str) -> Vec<PortInfo> {
    value
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 5 || (!fields[0].starts_with("tcp") && !fields[0].starts_with("udp"))
            {
                return None;
            }
            let (state, process_start) =
                if fields.get(5).is_some_and(|value| is_socket_state(value)) {
                    (fields[5].to_string(), 6)
                } else {
                    ("—".to_string(), 5)
                };
            let process = fields
                .get(process_start..)
                .map(|items| items.join(" "))
                .unwrap_or_default();
            Some(PortInfo {
                protocol: fields[0].to_string(),
                state,
                local_address: fields[3].to_string(),
                remote_address: fields[4].to_string(),
                pid: parse_netstat_pid(&process),
                process,
            })
        })
        .collect()
}

/// Похоже ли поле на состояние соединения.
fn is_socket_state(value: &str) -> bool {
    matches!(
        value,
        "LISTEN"
            | "ESTABLISHED"
            | "SYN_SENT"
            | "SYN_RECV"
            | "FIN_WAIT1"
            | "FIN_WAIT2"
            | "TIME_WAIT"
            | "CLOSE_WAIT"
            | "LAST_ACK"
            | "CLOSING"
            | "CLOSED"
            | "UNKNOWN"
    )
}

/// PID из поля `PID/программа`.
fn parse_netstat_pid(process: &str) -> Option<u32> {
    process
        .split_once("pid=")
        .map(|(_, value)| value)
        .or_else(|| process.split('/').next())
        .and_then(|value| {
            value
                .split(|character: char| !character.is_ascii_digit())
                .find(|value| !value.is_empty())
        })
        .and_then(|value| value.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Протокол, состояние, адреса и PID каждой строки.
    fn summary(ports: &[PortInfo]) -> Vec<(&str, &str, &str, &str, Option<u32>)> {
        ports
            .iter()
            .map(|port| {
                (
                    port.protocol.as_str(),
                    port.state.as_str(),
                    port.local_address.as_str(),
                    port.remote_address.as_str(),
                    port.pid,
                )
            })
            .collect()
    }

    /// Вывод `ss -H -tunap` из Debian 12.
    #[test]
    fn sockets_are_read_from_ss() {
        let ports = parse_ss_ports(
            "udp UNCONN    0      0         0.0.0.0:53            0.0.0.0:*  users:((\"nc\",pid=368,fd=3))\ntcp LISTEN    0      1       127.0.0.1:8080          0.0.0.0:*  users:((\"nc\",pid=367,fd=3))\ntcp TIME-WAIT 0      0      172.17.0.6:39496 151.101.130.132:80                            \n",
        );
        assert_eq!(
            summary(&ports),
            [
                ("udp", "UNCONN", "0.0.0.0:53", "0.0.0.0:*", Some(368)),
                ("tcp", "LISTEN", "127.0.0.1:8080", "0.0.0.0:*", Some(367)),
                (
                    "tcp",
                    "TIME-WAIT",
                    "172.17.0.6:39496",
                    "151.101.130.132:80",
                    None
                ),
            ]
        );
        assert_eq!(ports[1].process, "users:((\"nc\",pid=367,fd=3))");
    }

    /// Вывод `netstat -tunap`: у UDP состояния нет, а имя программы может
    /// содержать пробелы.
    #[test]
    fn sockets_are_read_from_netstat() {
        let ports = parse_netstat_ports(
            "tcp        0      0 0.0.0.0:22              0.0.0.0:*               LISTEN      1/sshd -D -e [liste\ntcp        0      0 172.17.0.6:39496        151.101.130.132:80      TIME_WAIT   -                   \nudp        0      0 0.0.0.0:53              0.0.0.0:*                           368/nc              \nActive UNIX domain sockets\n",
        );
        assert_eq!(
            summary(&ports),
            [
                ("tcp", "LISTEN", "0.0.0.0:22", "0.0.0.0:*", Some(1)),
                (
                    "tcp",
                    "TIME_WAIT",
                    "172.17.0.6:39496",
                    "151.101.130.132:80",
                    None
                ),
                ("udp", "—", "0.0.0.0:53", "0.0.0.0:*", Some(368)),
            ]
        );
        assert_eq!(ports[0].process, "1/sshd -D -e [liste");
    }
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::firewall_server_turn;
    use crate::ssh::live_tests::fw_server;

    /// Страницы портов сообщают о продолжении.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_ports_are_listed_by_pages() {
        let _turn = firewall_server_turn();
        let (live, id) = fw_server();
        let sockets = ports(&live.store, &id, 0, 500, None).unwrap();
        let ssh = sockets
            .items
            .iter()
            .find(|item| item.local_address == "0.0.0.0:22" && item.state == "LISTEN")
            .unwrap();
        assert_eq!((ssh.protocol.as_str(), ssh.pid), ("tcp", Some(1)));
        let first = ports(&live.store, &id, 0, 1, None).unwrap();
        assert_eq!((first.items.len(), first.has_more), (1, true));
    }
}
