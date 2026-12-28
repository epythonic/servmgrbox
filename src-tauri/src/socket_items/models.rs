//! Типы портов и соединений: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::process_group::{ContainerEngine, SystemdUnit};
use serde::{Deserialize, Serialize};

/// Протокол открытого порта или соединения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SocketProtocol {
    Tcp,
    Udp,
}

/// На каких адресах ждёт порт. Пускает ли к нему файрвол, отсюда не видно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ListenScope {
    /// Только сам сервер.
    Loopback,
    /// Один адрес сервера.
    Address,
    /// Все адреса.
    All,
}

/// Состояние соединения TCP; у UDP бывает только `Established`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SocketState {
    Established,
    SynSent,
    SynReceived,
    FinWait1,
    FinWait2,
    TimeWait,
    CloseWait,
    LastAck,
    Closing,
    Closed,
}

/// Сколько соединений с одним адресом в этом состоянии.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerState {
    pub state: SocketState,
    pub count: u64,
}

/// Соединения с одним удалённым адресом, сложенные вместе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub protocol: SocketProtocol,
    pub address: String,
    /// Удалённый порт; у клиентов открытого порта он случайный и не назван.
    pub port: Option<u16>,
    pub count: u64,
    pub states: Vec<PeerState>,
}

/// Полный счёт соединений, даже если адреса перечислены не все.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketCount {
    pub active: u64,
    pub opening: u64,
    pub closing: u64,
    /// Число разных удалённых адресов.
    pub addresses: u64,
}

/// Контейнер, которому принадлежит порт.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketContainer {
    pub engine: ContainerEngine,
    /// Начало идентификатора; известно, если контейнер живёт в сети сервера.
    pub id: Option<String>,
    /// Адрес и порт контейнера; известны, если порт опубликовал Docker. По
    /// адресу различаются контейнеры на одном порту разных адресов сервера.
    pub address: Option<String>,
    pub port: Option<u16>,
}

/// Учётная запись, от имени которой открыт порт.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketOwner {
    pub id: u32,
    pub name: Option<String>,
}

/// Открытый порт на одном адресе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listener {
    pub protocol: SocketProtocol,
    pub address: String,
    pub port: u16,
    pub scope: ListenScope,
    /// Принимает ли порт на `::` и IPv4; `None` — узнать не удалось.
    pub also_ipv4: Option<bool>,
    /// Номер сокета в ядре: пока порт открыт, он не меняется.
    pub socket: String,
    pub owner: SocketOwner,
    pub unit: Option<SystemdUnit>,
    pub container: Option<SocketContainer>,
    pub total: SocketCount,
    /// Самые частые адреса; все посчитаны в `total`.
    pub peers: Vec<Peer>,
}

/// Программа, которая держит открытый порт.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketProgram {
    pub socket: String,
    pub name: String,
    /// Процессы программы: один и тот же может держать несколько сокетов порта.
    pub pids: Vec<u32>,
    pub unit: Option<SystemdUnit>,
    pub container: Option<SocketContainer>,
}

/// Открытые порты и соединения сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocketList {
    pub listeners: Vec<Listener>,
    /// Куда подключается сам сервер; самые частые первыми.
    pub outgoing: Vec<Peer>,
    pub outgoing_total: SocketCount,
    /// Программы, которые видит пользователь соединения.
    pub programs: Vec<SocketProgram>,
    /// Читал root: других программ, чем в `programs`, уже не узнать.
    pub all_programs: bool,
    /// Порт, через который подключено приложение.
    pub ssh_port: Option<u16>,
}
