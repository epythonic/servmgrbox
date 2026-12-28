//! Типы заданий cron: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::cron_failure::CronFailure;
use crate::cron_schedule::{CronKind, CronSummary};
use serde::{Deserialize, Serialize};

/// Работает ли программа cron.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CronDaemon {
    Running,
    /// Процессы сервера видны, и cron среди них нет.
    Absent,
    /// Чужие процессы не видны или программа не узнана: ничего утверждать нельзя.
    Hidden,
}

/// Откуда задача.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum CronOrigin {
    /// Crontab подключённого пользователя; только такие задачи можно менять.
    User,
    /// Системный файл `path`.
    System { path: String, line: usize },
}

/// Почему cron этого сервера пропустит задачу.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CronSkipReason {
    /// `crond` из BusyBox системных файлов не читает.
    BusyBox,
    /// Файл с таким именем в `/etc/cron.d` не читается.
    FileName,
    /// Владелец файла или ссылки на него — не root.
    Owner,
    /// Писать в файл может не только владелец.
    Writable,
    /// Файл исполняемый: такие не читает cronie.
    Executable,
    /// У файла есть другие имена (жёсткие ссылки).
    HardLinks,
    /// Пользователя из строки на сервере нет. В Debian из-за этого пропускается
    /// весь файл.
    NoUser,
    /// Строка негодна. В Debian из-за неё пропускается весь файл.
    BadLine,
    /// Пустая на вид строка содержит возврат каретки: файл сохранён в Windows.
    CarriageReturn,
    /// После последней строки нет перевода строки.
    NoNewline,
}

/// Пропуск задачи.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CronSkip {
    pub reason: CronSkipReason,
    /// Строка файла, в которой дело, начиная с 1.
    pub line: Option<usize>,
}

/// Когда задача запустится.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum CronRun {
    /// Время по часам сервера в формате RFC 3339.
    Next { at: String },
    /// Вместе с программой cron.
    AtStart,
    /// Никогда: такой даты не бывает.
    Never,
    /// По поясу из файла, а не по часам сервера; время не считается.
    OtherZone { zone: String },
    /// Задача отключена.
    Disabled,
    /// Cron её пропустит.
    Skipped { skip: CronSkip },
    /// Расписание не понято или часы сервера не прочитаны.
    Unknown,
}

/// Задача cron.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CronJob {
    pub id: String,
    pub origin: CronOrigin,
    /// От чьего имени выполняется.
    pub user: String,
    pub schedule: String,
    pub summary: CronSummary,
    pub command: String,
    pub enabled: bool,
    pub run: CronRun,
}

/// Список задач и всё, без чего его легко понять неверно.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CronList {
    /// Часы сервера в формате RFC 3339.
    pub clock: Option<String>,
    pub program: CronKind,
    pub daemon: CronDaemon,
    pub jobs: Vec<CronJob>,
    /// Почему не прочитан crontab пользователя.
    pub user_failure: Option<CronFailure>,
    /// Системные файлы, которые нельзя прочитать.
    pub unread: Vec<String>,
    /// Файлы, показанные не целиком.
    pub cut: Vec<String>,
}

/// Ближайшие запуски расписания, которое ещё не сохранено.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CronForecast {
    pub summary: CronSummary,
    pub run: CronRun,
    /// До трёх запусков подряд по часам сервера, RFC 3339.
    pub runs: Vec<String>,
}

/// Что сделать с задачей пользователя.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CronAction {
    Enable,
    /// Задача остаётся в crontab закомментированной строкой.
    Disable,
    Delete,
}

/// Новая задача (без `id`) или правка существующей.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronJobInput {
    pub id: Option<String>,
    pub schedule: String,
    pub command: String,
    #[serde(default)]
    pub enabled: bool,
}

/// Результат изменения crontab пользователя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum CronWriteResult {
    /// Новый crontab установлен.
    Done,
    /// Crontab изменился на сервере за время правки. Ничего не записано.
    Changed,
    /// Задачи в том виде, в каком её видел пользователь, больше нет. Ничего
    /// не записано.
    Gone,
}
