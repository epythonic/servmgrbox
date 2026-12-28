//! Типы центра проблем: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::file_systems::FileSystem;
use crate::memory_load::MemoryStats;
use crate::models::ProblemLevel;
use crate::package_manager::PackageManager;
use crate::package_upgrades::SecurityUpdates;
use crate::reboot_need::RebootNeed;
use serde::{Deserialize, Serialize};

/// Какую часть признаков прочитать: у каждой свой период и своя причина сбоя.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProblemPart {
    /// Память, нагрузка, диски, службы.
    System,
    Containers,
    /// Исправления безопасности и перезагрузка.
    Updates,
}

/// Факты, по которым интерфейс решает, что с сервером не так.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "part", rename_all = "camelCase")]
pub enum ProblemSignals {
    System(SystemSignals),
    Containers(ContainerSignals),
    Updates(UpdateSignals),
}

/// Частые признаки. `None` — сервер этого не сообщил.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSignals {
    pub memory: Option<MemoryStats>,
    /// Средняя нагрузка за пять минут.
    pub load: Option<f64>,
    pub cores: Option<u32>,
    pub uptime_seconds: Option<u64>,
    pub disks: Vec<FileSystem>,
    pub services: FailedServices,
}

/// Службы systemd в состоянии сбоя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum FailedServices {
    /// На сервере нет systemd.
    Absent,
    /// systemd не ответил; почему — его словами.
    Unread {
        detail: String,
    },
    Known {
        names: Vec<String>,
    },
}

/// Что не так с контейнером.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerTrouble {
    /// Работает, но собственную проверку не проходит.
    Unhealthy,
    /// Завершается, и программа запускает его снова.
    Restarting,
}

/// Контейнер, с которым что-то не так.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TroubledContainer {
    pub name: String,
    pub trouble: ContainerTrouble,
}

/// Признаки контейнеров.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum ContainerSignals {
    /// На сервере нет ни Docker, ни Podman.
    Absent,
    /// Среда доступна только root, а проверка по расписанию его не использует.
    NeedsRoot,
    /// Среда не ответила; почему — её словами.
    Failed { detail: String },
    Known {
        troubled: Vec<TroubledContainer>,
        /// Проверены ли все контейнеры: очень длинный список читается не весь.
        complete: bool,
    },
}

/// Редкие признаки. Поля те же, что у [`SecurityState`]: два места не должны
/// отвечать по-разному.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSignals {
    pub manager: Option<PackageManager>,
    pub manager_name: String,
    pub updates: Option<SecurityUpdates>,
    pub reboot: RebootNeed,
    pub now: Option<i64>,
}

/// Проблема, которую пользователь скрыл, и уровень, который она тогда имела.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HiddenProblem {
    pub server_id: String,
    pub problem: String,
    pub level: ProblemLevel,
}
