//! Типы терминала: что интерфейс просит и что получает. Пара к ним — `models.ts`.

use crate::long_session::SessionEnd;
use serde::{Deserialize, Serialize};

/// Просьба открыть терминал.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalRequest {
    /// Идентификатор выбирает интерфейс: вывод приходит раньше ответа на просьбу.
    pub session_id: String,
    pub server_id: String,
    pub size: ScreenSize,
    /// Команда вместо оболочки.
    pub command: Option<String>,
}

/// Размер экрана терминала, знакомест.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct ScreenSize {
    pub cols: u32,
    pub rows: u32,
}

impl ScreenSize {
    /// Размер, который можно назвать программе. Окно, сжатое до пары знакомест,
    /// ломает строку ввода оболочки, и она не чинится, когда окно вернут.
    pub(super) fn usable(self) -> Self {
        Self {
            cols: self.cols.max(20),
            rows: self.rows.max(5),
        }
    }
}

/// Событие `terminal-output`. Столько же байт (`size`) интерфейс подтвердит,
/// когда их покажет.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalOutput {
    pub session_id: String,
    pub data: String,
    pub size: usize,
}

/// Событие `terminal-closed`: терминала больше нет.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalClosed {
    pub session_id: String,
    pub end: SessionEnd,
}

/// Что сейчас работает в терминале.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub(crate) enum TerminalJob {
    /// Ждёт только оболочка: закрытие ничего не оборвёт.
    Idle,
    /// Работает программа; имени нет, если сервер его не назвал.
    Running { name: Option<String> },
    /// Узнать не удалось.
    Unknown,
}
