//! Типы процессов: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::process_group::{ContainerEngine, SystemdUnit};
use serde::Serialize;

/// Состояние процесса по букве ядра.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProcessState {
    Running,
    Sleeping,
    /// Ждёт диска или сети и до конца ожидания не замечает даже KILL.
    Waiting,
    Stopped,
    /// Уже завершён; запись уберёт родитель.
    Zombie,
    /// Главный поток завершился, остальные работают.
    Headless,
    Idle,
    Other,
}

/// Процесс сервера. Узнаётся по паре «номер, время запуска»: один номер по
/// очереди достаётся разным процессам.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    /// Время запуска в тиках от включения сервера.
    pub started_ticks: u64,
    pub parent: u32,
    pub name: String,
    /// Начало командной строки; `None`, если её нет или ей нельзя верить.
    pub command: Option<String>,
    pub user_id: u32,
    /// Имя пользователя; `None`, если сервер его не знает.
    pub user: Option<String>,
    pub state: ProcessState,
    pub kernel: bool,
    pub threads: u32,
    /// Сколько тиков процессора процесс занял с запуска.
    pub cpu_ticks: u64,
    /// То же полсекунды назад, если счётчики читались дважды.
    pub earlier_cpu_ticks: Option<u64>,
    /// Занятая память вместе с общей; у потоков ядра её нет.
    pub memory_bytes: Option<u64>,
    /// Через процесс идёт это подключение.
    pub guards_access: bool,
}

/// Процессы сервера и то, без чего их счётчики ничего не значат.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessList {
    pub processes: Vec<ProcessInfo>,
    /// Время работы сервера в секундах, когда прочитаны счётчики.
    pub uptime_seconds: f64,
    /// То же для `earlier_cpu_ticks`.
    pub earlier_uptime_seconds: Option<f64>,
    pub ticks_per_second: u32,
    pub cores: Option<u32>,
    pub memory_total_bytes: Option<u64>,
    /// Сервер показывает пользователю только его собственные процессы.
    pub own_only: bool,
}

/// Контейнер, в котором работает процесс.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessContainer {
    pub engine: ContainerEngine,
    /// Начало идентификатора.
    pub id: String,
}

/// Сведения о процессе, которых нет в списке.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessDetails {
    /// Полная командная строка; `None`, если её нет.
    pub command: Option<String>,
    /// Рабочая папка и файл программы; чужие видны не всем.
    pub folder: Option<String>,
    pub program: Option<String>,
    pub unit: Option<SystemdUnit>,
    pub container: Option<ProcessContainer>,
}

/// Чем закончилось завершение процесса.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SignalOutcome {
    Ended,
    /// Через три секунды процесс ещё работает.
    Running,
    /// Завершён, но родитель ещё не убрал запись.
    Zombie,
}
