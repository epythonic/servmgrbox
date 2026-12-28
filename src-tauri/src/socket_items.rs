//! Открытые порты и соединения: чтение по уже взятому соединению и разбор ответа
//! `scripts/socket_list.sh` и `scripts/socket_owners.sh` — адреса и порты из вида
//! ядра, службы и контейнеры по группам процессов. Этим пользуются раздел «Порты и
//! соединения» и опись сервера.

mod models;

pub(crate) use self::models::*;
use crate::kernel_address::kernel_address;
use crate::models::ServerProfile;
use crate::process_group::ContainerEngine;
use crate::process_group::{container_of, unit_of};
use crate::script_output::{new_mark, sections};
use crate::ssh::Limits;
use crate::ssh::SshClient;
use crate::storage::Store;
use crate::sudo::read_root_script;
use crate::AppError;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::time::Duration;

/// Скрипты; те же файлы проверяют сценарии в `scripts/access/`.
const LIST_SCRIPT: &str = include_str!("scripts/socket_list.sh");
const OWNERS_SCRIPT: &str = include_str!("scripts/socket_owners.sh");
/// Предел вывода. Соединения сложены на сервере, поэтому растёт он с числом
/// открытых портов, а не соединений.
const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;

/// Отказ для ответа без конца: порт без строки выглядел бы закрытым.
fn whole(output: &str, mark: &str) -> Result<(), AppError> {
    if sections(output, mark).contains_key("end") {
        return Ok(());
    }
    Err("The server returned an incomplete list of ports".into())
}

/// Порты и соединения с программами, которые видны пользователю соединения.
/// Ничего не меняет, root не нужен. `patience` — сколько ждать вывода.
pub(crate) fn read(client: &mut SshClient, patience: Duration) -> Result<SocketList, AppError> {
    let mark = new_mark();
    let output = client.read_script(
        &format!("{LIST_SCRIPT}\n{OWNERS_SCRIPT}"),
        &[&mark],
        Limits::of_output(OUTPUT_LIMIT).with_silence(patience),
    )?;
    whole(&output, &mark)?;
    Ok(list(&output, &mark))
}

/// То же глазами root: видны программы всех пользователей.
pub(crate) fn read_as_root(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
) -> Result<SocketList, AppError> {
    let script = format!("{LIST_SCRIPT}\n{OWNERS_SCRIPT}");
    let (output, mark) = as_root(client, profile, store, &script)?;
    Ok(list(&output, &mark))
}

/// Только программы открытых портов глазами root.
pub(crate) fn owners_as_root(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
) -> Result<Vec<SocketProgram>, AppError> {
    let (output, mark) = as_root(client, profile, store, OWNERS_SCRIPT)?;
    let parts = sections(&output, &mark);
    Ok(programs(
        parts.get("owners").map(Vec::as_slice).unwrap_or_default(),
    ))
}

/// Выполняет скрипт от root и возвращает целый ответ с его меткой.
fn as_root(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    script: &str,
) -> Result<(String, String), AppError> {
    let mark = new_mark();
    let output = read_root_script(
        client,
        profile,
        store,
        script,
        &[&mark],
        Limits::of_output(OUTPUT_LIMIT),
    )?;
    whole(&output, &mark)?;
    Ok((output, mark))
}

/// Порт из шестнадцатеричного вида.
fn port(hex: &str) -> Option<u16> {
    u16::from_str_radix(hex, 16).ok()
}

/// Протокол по имени файла ядра.
fn protocol(word: &str) -> Option<SocketProtocol> {
    match word {
        "tcp" => Some(SocketProtocol::Tcp),
        "udp" => Some(SocketProtocol::Udp),
        _ => None,
    }
}

/// Состояние соединения по номеру из ядра.
fn state(code: &str) -> SocketState {
    match code {
        "01" => SocketState::Established,
        "02" => SocketState::SynSent,
        "03" | "0C" => SocketState::SynReceived,
        "04" => SocketState::FinWait1,
        "05" => SocketState::FinWait2,
        "06" => SocketState::TimeWait,
        "08" => SocketState::CloseWait,
        "09" => SocketState::LastAck,
        "0B" => SocketState::Closing,
        _ => SocketState::Closed,
    }
}

/// Откуда доступен порт на этом адресе, не считая файрвола.
fn scope(address: IpAddr) -> ListenScope {
    if address.is_unspecified() {
        ListenScope::All
    } else if address.is_loopback() {
        ListenScope::Loopback
    } else {
        ListenScope::Address
    }
}

/// Контейнер, в котором работает сама программа порта: он живёт в сети сервера.
fn in_container(group: &str) -> Option<SocketContainer> {
    container_of(group).map(|(engine, id)| SocketContainer {
        engine,
        id: Some(id),
        address: None,
        port: None,
    })
}

/// Порт контейнера, который держит `docker-proxy`.
struct Proxy {
    protocol: SocketProtocol,
    address: IpAddr,
    port: u16,
    container_address: Option<String>,
    container_port: Option<u16>,
}

/// Разбирает командную строку `docker-proxy`.
fn proxy(line: &str) -> Option<Proxy> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let value = |name: &str| {
        let index = words.iter().position(|word| *word == name)?;
        words.get(index + 1).copied()
    };
    Some(Proxy {
        protocol: protocol(value("-proto")?)?,
        address: value("-host-ip")?.parse().ok()?,
        port: value("-host-port")?.parse().ok()?,
        container_address: value("-container-ip").map(str::to_string),
        container_port: value("-container-port").and_then(|port| port.parse().ok()),
    })
}

/// Программы из части `owners`: процессы одной программы на одном сокете
/// складываются.
fn programs(lines: &[&str]) -> Vec<SocketProgram> {
    let mut found: Vec<SocketProgram> = Vec::new();
    for line in lines {
        let fields: Vec<&str> = line.splitn(4, '\t').collect();
        let &[socket, pid, group, name] = fields.as_slice() else {
            continue;
        };
        let Ok(pid) = pid.parse() else { continue };
        // Порт контейнера Podman держит не его программа, а помощник.
        let container = in_container(group).or_else(|| {
            matches!(name, "conmon" | "rootlessport").then_some(SocketContainer {
                engine: ContainerEngine::Podman,
                id: None,
                address: None,
                port: None,
            })
        });
        let unit = unit_of(group);
        let same = found.iter_mut().find(|program| {
            program.socket == socket && program.name == name && program.unit == unit
        });
        match same {
            Some(program) => program.pids.push(pid),
            None => found.push(SocketProgram {
                socket: socket.to_string(),
                name: name.to_string(),
                pids: vec![pid],
                unit,
                container,
            }),
        }
    }
    found
}

/// Итог соединений из строки части `totals` без слов о том, чьи они.
fn count(fields: &[&str]) -> Option<SocketCount> {
    let number = |index: usize| fields.get(index)?.parse().ok();
    Some(SocketCount {
        active: number(0)?,
        opening: number(1)?,
        closing: number(2)?,
        addresses: number(3)?,
    })
}

/// Удалённый адрес из строки части `peers` без слов о том, чей он.
fn peer(protocol: SocketProtocol, fields: &[&str], big_endian: bool) -> Option<Peer> {
    let &[remote, remote_port, total, states] = fields else {
        return None;
    };
    Some(Peer {
        protocol,
        address: kernel_address(remote, big_endian)?.to_string(),
        port: match remote_port {
            "-" => None,
            hex => Some(port(hex)?),
        },
        count: total.parse().ok()?,
        states: states
            .split(',')
            .filter_map(|pair| {
                let (code, count) = pair.split_once('=')?;
                Some(PeerState {
                    state: state(code),
                    count: count.parse().ok()?,
                })
            })
            .collect(),
    })
}

/// Делит строку на слова «чьи» и остальное.
fn whose(line: &str) -> Option<(String, Vec<&str>)> {
    let fields: Vec<&str> = line.split(' ').collect();
    let (key, rest) = fields.split_at_checked(4)?;
    Some((key.join(" "), rest.to_vec()))
}

/// Ответ скрипта по частям, из которых собираются порты.
struct Answer<'a> {
    parts: HashMap<&'a str, Vec<&'a str>>,
    big_endian: bool,
    users: HashMap<u32, &'a str>,
    /// Сокет → его группа процессов и отметка «только IPv6».
    units: HashMap<&'a str, (&'a str, &'a str)>,
    proxies: Vec<Proxy>,
}

impl<'a> Answer<'a> {
    /// Делит ответ на части и читает справочники: пользователей, единицы systemd и
    /// `docker-proxy`.
    fn new(output: &'a str, mark: &str) -> Self {
        let parts = sections(output, mark);
        let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
        let user = |line: &&'a str| {
            let (id, name) = line.split_once(' ')?;
            Some((id.parse().ok()?, name))
        };
        let unit = |line: &&'a str| {
            let mut fields = line.split(' ');
            let found = (fields.next()?, (fields.next()?, fields.next()?));
            fields.next().is_none().then_some(found)
        };
        Self {
            big_endian: lines("order") == ["big"],
            users: lines("users").iter().filter_map(user).collect(),
            units: lines("units").iter().filter_map(unit).collect(),
            proxies: lines("proxies")
                .iter()
                .filter_map(|line| proxy(line))
                .collect(),
            parts,
        }
    }

    /// Строки части; пусто, если её нет.
    fn lines(&self, name: &str) -> &[&'a str] {
        self.parts.get(name).map(Vec::as_slice).unwrap_or_default()
    }

    /// Соединения каждого порта и исходящие, по словам о том, чьи они.
    fn totals(&self) -> HashMap<String, SocketCount> {
        let total = |line: &&str| {
            let (key, rest) = whose(line)?;
            Some((key, count(&rest)?))
        };
        self.lines("totals").iter().filter_map(total).collect()
    }

    /// Удалённые адреса по тем же словам.
    fn peers(&self) -> HashMap<String, Vec<Peer>> {
        let mut peers: HashMap<String, Vec<Peer>> = HashMap::new();
        for line in self.lines("peers") {
            let word = line.split(' ').next().unwrap_or_default();
            let (Some((key, rest)), Some(protocol)) = (whose(line), protocol(word)) else {
                continue;
            };
            if let Some(peer) = peer(protocol, &rest, self.big_endian) {
                peers.entry(key).or_default().push(peer);
            }
        }
        peers
    }

    /// Открытый порт из строки части `listeners` и слова о том, чьи его соединения;
    /// самих соединений в нём ещё нет.
    fn listener(&self, line: &str) -> Option<(String, Listener)> {
        let fields: Vec<&str> = line.split(' ').collect();
        let &[word, _, address, hex_port, owner, socket] = fields.as_slice() else {
            return None;
        };
        let protocol = protocol(word)?;
        let ip = kernel_address(address, self.big_endian)?;
        let port = port(hex_port)?;
        let owner = owner.parse().ok()?;
        let (group, only) = self.units.get(socket).copied().unwrap_or(("-", "-"));
        let listener = Listener {
            protocol,
            address: ip.to_string(),
            port,
            scope: scope(ip),
            also_ipv4: match only {
                "0" => Some(true),
                "1" => Some(false),
                // Ответ для `::` уточняет `settle_ipv4`: нужны остальные порты.
                _ if ip == IpAddr::V6(Ipv6Addr::UNSPECIFIED) => None,
                _ => Some(false),
            },
            socket: socket.to_string(),
            owner: SocketOwner {
                id: owner,
                name: self.users.get(&owner).map(ToString::to_string),
            },
            unit: unit_of(group),
            container: self
                .proxied(protocol, ip, port)
                .or_else(|| in_container(group)),
            total: SocketCount::default(),
            peers: Vec::new(),
        };
        Some((fields[..4].join(" "), listener))
    }

    /// Контейнер, порт которого держит `docker-proxy`.
    fn proxied(&self, protocol: SocketProtocol, ip: IpAddr, port: u16) -> Option<SocketContainer> {
        let proxy = self.proxies.iter().find(|proxy| {
            proxy.protocol == protocol && proxy.address == ip && proxy.port == port
        })?;
        Some(SocketContainer {
            engine: ContainerEngine::Docker,
            id: None,
            address: proxy.container_address.clone(),
            port: proxy.container_port,
        })
    }
}

/// Уточняет, принимает ли порт на `::` и IPv4: тот же порт на 0.0.0.0 занят
/// отдельно — значит, нет.
fn settle_ipv4(listeners: &mut [Listener]) {
    let on_ipv4: Vec<(SocketProtocol, u16)> = listeners
        .iter()
        .filter(|listener| listener.address == "0.0.0.0")
        .map(|listener| (listener.protocol, listener.port))
        .collect();
    for listener in listeners {
        if listener.also_ipv4.is_none() && on_ipv4.contains(&(listener.protocol, listener.port)) {
            listener.also_ipv4 = Some(false);
        }
    }
}

/// Собирает открытые порты и соединения из ответа скриптов.
fn list(output: &str, mark: &str) -> SocketList {
    let answer = Answer::new(output, mark);
    let mut totals = answer.totals();
    let mut peers = answer.peers();
    let mut listeners = Vec::new();
    for line in answer.lines("listeners") {
        let Some((key, mut listener)) = answer.listener(line) else {
            continue;
        };
        // На одном адресе может ждать несколько сокетов, и чьё соединение, ядро
        // не говорит. Оно считается один раз, у первого.
        listener.total = totals.remove(&key).unwrap_or_default();
        listener.peers = peers.remove(&key).unwrap_or_default();
        listeners.push(listener);
    }
    settle_ipv4(&mut listeners);
    listeners.sort_by(|one, other| {
        (one.port, one.protocol, &one.address).cmp(&(other.port, other.protocol, &other.address))
    });

    let mut outgoing: Vec<Peer> = ["tcp out - -", "udp out - -"]
        .into_iter()
        .flat_map(|key| peers.remove(key).unwrap_or_default())
        .collect();
    outgoing.sort_by_key(|peer| std::cmp::Reverse(peer.count));

    SocketList {
        listeners,
        outgoing,
        outgoing_total: totals.remove("all out - -").unwrap_or_default(),
        programs: programs(answer.lines("owners")),
        all_programs: answer.lines("user") == ["0"],
        // Четвёртое слово SSH_CONNECTION — порт, принявший соединение.
        ssh_port: answer
            .lines("connection")
            .first()
            .and_then(|line| line.split_whitespace().nth(3)?.parse().ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_group::SystemdUnit;

    /// Ответ собран из строк, снятых в Debian 12 и Docker 29.
    const ANSWER: &str = "M order\nlittle\nM listeners\ntcp 4 00000000 0016 0 101\ntcp 6 00000000000000000000000000000000 0016 0 102\ntcp 4 0100007F 1538 999 103\nudp 4 00000000 0035 7 104\ntcp 4 00000000 1F90 0 105\ntcp 6 00000000000000000000000000000000 1E61 0 106\ntcp 6 5634 0 0 0\ntcp 6 5634 12FDDEBC9A78563412F0DEBC9A78 20FB 0 107\nM totals\ntcp 4 00000000 0016 2 0 1 2\nall out - - 4 1 0 2\nM peers\ntcp 4 00000000 0016 0100000A - 2 01=1,06=1\ntcp 4 00000000 0016 0200000A - 1 01=1\ntcp out - - 0300000A 01BB 4 01=3,02=1\nudp out - - 08080808 0035 1 01=1\ntcp 6 00000000000000000000000000000000 1E61 0000000000000000FFFF00000900007F - 1 01=1\nM users\n0 root\n999 postgres\nM units\n101 /system.slice/ssh.service -\n102 /system.slice/ssh.service 1\n106 /system.slice/late.socket 0\nM proxies\n/usr/local/bin/docker-proxy -proto tcp -host-ip 0.0.0.0 -host-port 8080 -container-ip 172.18.0.2 -container-port 80 -use-listen-fd \nM connection\n10.0.0.1 50000 10.0.0.9 22\nM user\n1000\nM owners\n103\t70\t/system.slice/system-postgresql.slice/postgresql@15-main.service\tpostgres\n103\t71\t/system.slice/system-postgresql.slice/postgresql@15-main.service\tpostgres\n";

    /// Единица systemd с этим именем.
    fn unit(name: &str, user: bool) -> Option<SystemdUnit> {
        Some(SystemdUnit {
            name: name.to_string(),
            user,
        })
    }

    /// Порт по номеру.
    fn at(list: &SocketList, port: u16) -> &Listener {
        list.listeners
            .iter()
            .find(|listener| listener.port == port)
            .unwrap()
    }

    /// Открытые порты: адреса, владельцы, службы, контейнер и соединения.
    #[test]
    fn open_ports_are_read() {
        let list = list(ANSWER, "M");
        let ports: Vec<u16> = list
            .listeners
            .iter()
            .map(|listener| listener.port)
            .collect();
        // Испорченные строки пропущены.
        assert_eq!(ports, [22, 22, 53, 5432, 7777, 8080]);
        let ssh = at(&list, 22);
        assert_eq!(ssh.scope, ListenScope::All);
        assert_eq!(ssh.unit, unit("ssh.service", false));
        assert_eq!(ssh.total.active, 2);
        assert_eq!(ssh.total.addresses, 2);
        assert_eq!(ssh.peers[0].address, "10.0.0.1");
        assert_eq!(ssh.peers[0].port, None);
        assert_eq!(
            ssh.peers[0].states,
            [
                PeerState {
                    state: SocketState::Established,
                    count: 1
                },
                PeerState {
                    state: SocketState::TimeWait,
                    count: 1
                }
            ]
        );
        let database = at(&list, 5432);
        assert_eq!(database.scope, ListenScope::Loopback);
        assert_eq!(database.owner.name.as_deref(), Some("postgres"));
        let dns = at(&list, 53);
        assert_eq!((dns.protocol, dns.owner.id), (SocketProtocol::Udp, 7));
        assert_eq!(dns.owner.name, None);
        assert_eq!(
            at(&list, 8080).container,
            Some(SocketContainer {
                engine: ContainerEngine::Docker,
                id: None,
                address: Some("172.18.0.2".to_string()),
                port: Some(80)
            })
        );
        assert_eq!(list.ssh_port, Some(22));
        assert!(!list.all_programs);
    }

    /// Принимает ли `::` и IPv4: по ss, по занятому 0.0.0.0 или неизвестно.
    #[test]
    fn a_port_on_ipv6_may_take_ipv4() {
        let read = list(ANSWER, "M");
        let late = at(&read, 7777);
        assert_eq!(late.also_ipv4, Some(true));
        assert_eq!(late.unit, unit("late.socket", false));
        assert_eq!(late.peers[0].address, "127.0.0.9");
        let silent = ANSWER
            .replace("102 /system.slice/ssh.service 1\n", "")
            .replace("106 /system.slice/late.socket 0\n", "");
        let read = list(&silent, "M");
        assert_eq!(read.listeners[1].address, "::");
        assert_eq!(read.listeners[1].also_ipv4, Some(false));
        assert_eq!(at(&read, 7777).also_ipv4, None);
    }

    /// Несколько сокетов на одном адресе: соединения посчитаны один раз.
    #[test]
    fn a_shared_address_counts_its_connections_once() {
        let shared = ANSWER.replace(
            "tcp 4 0100007F 1538",
            "tcp 4 00000000 0016 0 109\ntcp 4 0100007F 1538",
        );
        let read = list(&shared, "M");
        let ssh: Vec<_> = read
            .listeners
            .iter()
            .filter(|listener| listener.address == "0.0.0.0" && listener.port == 22)
            .map(|listener| (listener.total.active, listener.peers.len()))
            .collect();
        assert_eq!(ssh, [(2, 2), (0, 0)]);
    }

    /// Исходящие соединения обоих протоколов сложены вместе.
    #[test]
    fn outgoing_connections_are_apart() {
        let list = list(ANSWER, "M");
        let outgoing: Vec<_> = list
            .outgoing
            .iter()
            .map(|peer| (peer.address.as_str(), peer.port, peer.count))
            .collect();
        assert_eq!(
            outgoing,
            [("10.0.0.3", Some(443), 4), ("8.8.8.8", Some(53), 1)]
        );
        assert_eq!(list.outgoing_total.active, 4);
        assert_eq!(list.outgoing_total.addresses, 2);
        assert_eq!(list.outgoing[1].protocol, SocketProtocol::Udp);
    }

    /// Процессы одной программы сложены, а имя остаётся таким, как в ядре.
    #[test]
    fn programs_are_named() {
        let read = list(ANSWER, "M").programs;
        assert_eq!(read.len(), 1);
        assert_eq!(
            (read[0].name.as_str(), read[0].pids.as_slice()),
            ("postgres", [70, 71].as_slice())
        );
        assert_eq!(read[0].unit, unit("postgresql@15-main.service", false));
        let odd = programs(&["1\t2\t/\tmy \"odd) app\tx", "broken"]);
        assert_eq!(odd.len(), 1);
        assert_eq!(odd[0].name, "my \"odd) app\tx");
        assert_eq!(odd[0].unit, None);
    }

    /// Порт, который держит `conmon`, принадлежит контейнеру Podman, а не службе.
    #[test]
    fn a_port_of_conmon_belongs_to_a_container() {
        let podman = programs(&["1\t2\t/system.slice/x.service\tconmon"]);
        assert_eq!(
            podman[0].container.as_ref().unwrap().engine,
            ContainerEngine::Podman
        );
    }
}
