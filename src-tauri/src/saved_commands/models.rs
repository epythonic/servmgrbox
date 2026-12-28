//! Типы сохранённых команд: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use serde::{Deserialize, Serialize};

/// Сохранённая команда.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCommand {
    pub id: String,
    /// Сервер, у которого она есть; `None` — у всех.
    pub server_id: Option<String>,
    pub name: String,
    pub command: String,
    /// Выполнять от root.
    pub as_root: bool,
    /// Спрашивать согласия перед запуском.
    pub ask: bool,
}

/// Поля формы команды; у новой нет `id`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCommandInput {
    pub id: Option<String>,
    pub server_id: Option<String>,
    pub name: String,
    pub command: String,
    pub as_root: bool,
    pub ask: bool,
}

/// Чем закончилась сохранённая команда.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CommandOutcome {
    /// Закончилась сама. Код больше 128 оболочка даёт и команде, убитой
    /// сигналом. `background` — сколько процессов она оставила работать.
    Finished { exit_code: i32, background: usize },
    /// Остановлена по просьбе пользователя; `remains` — не вся.
    Stopped { remains: bool },
    /// Связь потеряна: команда могла и закончиться, и работать дальше.
    Unknown,
}

/// Законченный запуск сохранённой команды.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRun {
    pub outcome: CommandOutcome,
    /// Конец вывода команды вместе с её ошибками.
    pub output: String,
    /// Сколько байт перед ним отброшено.
    pub dropped: usize,
}

/// Порция вывода команды, которая ещё выполняется.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandOutput {
    pub operation_id: String,
    pub text: String,
    /// Сколько байт пропущено между прошлой порцией и этой.
    pub skipped: usize,
}
