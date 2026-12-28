//! Типы обзора: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::file_systems::FileSystem;
use crate::memory_load::{MemoryStats, SwapStats};
use crate::ssh::ServerCapabilities;
use serde::Serialize;

/// Удачное подключение к серверу и то, что на нём есть.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConnection {
    pub server_id: String,
    pub connected_at: String,
    /// От этого зависит, какие разделы открываются; узнаётся сразу после входа.
    pub capabilities: ServerCapabilities,
}

/// Сетевой интерфейс в обзоре. Имени нет, когда сервер назвал только адреса
/// (`hostname -I` без программы `ip`).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OverviewInterface {
    pub name: Option<String>,
    pub addresses: Vec<String>,
}

/// Счётчики времени процессора из `/proc/stat` с начала работы сервера. Их
/// разница между двумя чтениями даёт загрузку за этот промежуток.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CpuTicks {
    /// Время не в простое: всё, кроме idle и iowait.
    pub busy: u64,
    pub total: u64,
}

/// Процессор в обзоре. Каждое поле — то, что сервер сообщил; `None` значит,
/// что он этого не сообщил.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CpuOverview {
    pub ticks: Option<CpuTicks>,
    /// Загрузка за четверть секунды внутри одного чтения, в процентах. Нужна,
    /// пока нет второго чтения; дальше интерфейс считает по `ticks`.
    pub percent: Option<f64>,
    pub cores: Option<u32>,
    pub model: Option<String>,
}

/// Обзор сервера одним ответом. Чего сервер не сообщил, того в ответе нет:
/// `None` или пустой список, а не ноль и не слово-заглушка.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerOverview {
    pub server_id: String,
    /// Когда приложение получило ответ, по своим часам.
    pub collected_at: String,
    pub hostname: Option<String>,
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub architecture: Option<String>,
    pub cpu: CpuOverview,
    /// `None` — память прочитать не удалось.
    pub memory: Option<MemoryStats>,
    /// `None` — сведений нет; нулевой объём — подкачка не настроена.
    pub swap: Option<SwapStats>,
    pub disks: Vec<FileSystem>,
    pub uptime_seconds: Option<u64>,
    /// Средняя нагрузка за 1, 5 и 15 минут.
    pub load_averages: Option<[f64; 3]>,
    pub interfaces: Vec<OverviewInterface>,
}
