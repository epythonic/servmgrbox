//! Типы журналов: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use serde::{Deserialize, Serialize};

/// Откуда журнал.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LogSource {
    /// Системный журнал: journald, а без него память или файл `syslogd`.
    System,
    /// Записи одной службы systemd.
    Service {
        name: String,
    },
    Container {
        name: String,
    },
    /// Запущенный проект Compose; `service` оставляет одну его службу.
    Compose {
        project: String,
        service: Option<String>,
    },
    /// Файл сервера, а с `container` — файл внутри контейнера.
    File {
        path: String,
        container: Option<String>,
    },
}

/// С какого времени показывать записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogPeriod {
    /// За последний час.
    Hour,
    /// С начала дня по часам сервера.
    Today,
}

/// Наименьшая важность записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Error,
    Warning,
}

/// Какой журнал показать. Время и уровень действуют, только если источник их
/// понимает: время — у journald, контейнеров и Compose, уровень — у journald.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRequest {
    pub source: LogSource,
    /// Сколько последних строк показать до новых.
    pub lines: u32,
    pub since: Option<LogPeriod>,
    pub level: Option<LogLevel>,
}

/// Что на самом деле показано.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LogOrigin {
    /// Журнал systemd.
    Journal,
    /// Память `syslogd`.
    Buffer,
    File {
        path: String,
    },
    /// Docker, Podman или Compose.
    Program,
}

/// Файл журнала из `/var/log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogFile {
    pub path: String,
    /// Байт.
    pub size: u64,
    /// Время изменения, секунды с начала эпохи.
    pub modified: i64,
    /// Может ли читать его тот, от чьего имени прочитан список.
    pub readable: bool,
}

/// Файлы журналов, свежие первыми.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogFiles {
    pub files: Vec<LogFile>,
    /// Есть папки, в которые войти нельзя: файлы в них не названы.
    pub closed_folders: bool,
    /// Файлов больше предела.
    pub truncated: bool,
}
