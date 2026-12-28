//! Типы туннелей: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::tunnel_failure::TunnelFailure;
use serde::{Deserialize, Serialize};

/// Куда ведёт туннель.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TunnelKind {
    /// Порт этого компьютера ведёт к цели, видной с сервера.
    Local,
    /// Порт сервера ведёт к цели, видной с этого компьютера.
    Remote,
    /// Прокси SOCKS5 на этом компьютере: цель называет программа.
    Socks,
}

impl TunnelKind {
    /// Слово, которым вид записан в базе.
    pub fn word(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Socks => "socks",
        }
    }

    /// Вид по слову из базы; `None`, если слово незнакомо.
    pub fn from_word(word: &str) -> Option<Self> {
        [Self::Local, Self::Remote, Self::Socks]
            .into_iter()
            .find(|kind| kind.word() == word)
    }
}

/// Сохранённый туннель.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelConfig {
    pub id: String,
    pub server_id: String,
    pub name: String,
    pub kind: TunnelKind,
    /// Где принимаются соединения: на этом компьютере, у обратного — на сервере.
    pub bind_host: String,
    pub bind_port: u16,
    /// Цель; у SOCKS5 пуста.
    pub target_host: String,
    pub target_port: u16,
}

/// Поля формы туннеля; проверяет их `tunnels::check`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelInput {
    /// `None` у нового туннеля.
    pub id: Option<String>,
    pub server_id: String,
    pub name: String,
    pub kind: TunnelKind,
    pub bind_host: String,
    pub bind_port: u32,
    pub target_host: String,
    pub target_port: u32,
}

/// Почему соединение через работающий туннель не состоялось.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TunnelRefusalReason {
    /// Пересылку запрещает sshd.
    Forbidden,
    /// Сервер не смог подключиться к цели: порт закрыт или имя не найдено.
    Unreachable,
    /// Ответа о цели нет слишком долго.
    Silent,
    /// Цель на этом компьютере не отвечает (обратный туннель).
    Local,
}

/// Последнее несостоявшееся соединение туннеля.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelRefusal {
    /// Когда, в миллисекундах от 1970 года.
    pub at: i64,
    pub target: String,
    pub reason: TunnelRefusalReason,
    /// Сообщение системы; пусто, если его нет.
    pub detail: String,
}

/// Можно ли пользоваться туннелем.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum TunnelState {
    Stopped,
    Starting,
    /// Порт слушается, вход на сервер выполнен.
    Running {
        /// С какого времени, в миллисекундах от 1970 года.
        since: i64,
        /// Сколько соединений открыто.
        connections: usize,
        /// Адреса, на которых туннель слушает на самом деле; `None` — у
        /// обратного их узнать не удалось.
        listens: Option<Vec<String>>,
        /// Сервер слушает только у себя, хотя просили шире (`GatewayPorts`).
        narrowed: bool,
        last_refusal: Option<TunnelRefusal>,
    },
    /// Связь потеряна, порт этого компьютера занят, попытки продолжаются.
    Reconnecting {
        failure: TunnelFailure,
        /// Когда следующая попытка, в миллисекундах от 1970 года.
        retry_at: i64,
    },
    /// Не запустился или остановился сам.
    Failed {
        failure: TunnelFailure,
    },
}

/// Состояние туннеля с номером изменения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TunnelReport {
    pub id: String,
    pub server_id: String,
    /// Растёт с каждым изменением любого туннеля: по нему опоздавшее состояние
    /// отличается от нового.
    pub revision: u64,
    pub state: TunnelState,
}
