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

/// Чем закончилось то, о чём сообщение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageOutcome {
    /// Проблема ещё есть.
    Going,
    /// Закончилась, и это видно по проверкам.
    Ended,
    /// Закончилась, пока сервер не проверялся: известно только, к какому времени.
    EndedUnseen,
    /// Сервер больше не проверяется, и что с проблемой, неизвестно.
    Unknown,
}

impl MessageOutcome {
    /// Слово, которым исход записан в базе.
    pub fn word(self) -> &'static str {
        match self {
            Self::Going => "going",
            Self::Ended => "ended",
            Self::EndedUnseen => "endedUnseen",
            Self::Unknown => "unknown",
        }
    }

    /// Исход по слову из базы; `None` — слово написала другая версия.
    pub fn parse(word: &str) -> Option<Self> {
        [Self::Going, Self::Ended, Self::EndedUnseen, Self::Unknown]
            .into_iter()
            .find(|outcome| outcome.word() == word)
    }
}

/// Сообщение о сервере. Время — в миллисекундах по часам приложения.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerMessage {
    /// Номер выбирает интерфейс, поэтому повторная запись второй не создаёт.
    pub id: String,
    /// `None` — сообщение обо всех серверах сразу: пропала сеть.
    pub server_id: Option<String>,
    /// О чём оно: ключ проблемы (`disk:/var`) или потеря связи.
    pub topic: String,
    /// Самый тяжёлый уровень за всё время.
    pub level: ProblemLevel,
    /// Факт, из которого интерфейс строит слова на своём языке. Бэкенд его не
    /// толкует.
    pub fact: serde_json::Value,
    pub started_at: i64,
    /// Когда о ней последний раз было что сказать: она началась, повторилась или
    /// стала тяжелее. По нему список упорядочен.
    pub raised_at: i64,
    /// Когда проблему последний раз видели.
    pub checked_at: i64,
    pub ended_at: Option<i64>,
    pub outcome: MessageOutcome,
    /// Сколько раз это случилось.
    pub times: u32,
    /// Видел ли сообщение пользователь.
    pub seen: bool,
}
