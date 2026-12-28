//! Причина отказа в действии с проектом Compose или в чтении его файлов.
//!
//! Как и у контейнеров, причину назначает приложение: по проверке до действия
//! или по чтению после него, но не по тексту программы. Его могла напечатать
//! сборка образа. Интерфейс пишет объяснение по коду на своём языке, а
//! сообщение программы показывает рядом как есть.

use crate::compose::{ComposeChanges, ComposeProject};
use serde::Serialize;

/// Почему действие не выполнено или сведения не прочитаны.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ComposeReason {
    /// Проекта или службы больше нет.
    NotFound,
    /// Файла проекта нет; его путь в `target`.
    NoFile,
    /// Программа не приняла файлы проекта.
    InvalidFile,
    /// Папка уже запущена как проект из `target`, возможно, из других файлов.
    /// Имя у них было бы общим, и действие задело бы его контейнеры.
    Occupied,
    /// Пересоздались бы службы, на которые пользователь не соглашался; они в
    /// `changes`.
    Changed,
    /// Значение, которое приложение не отправляет; оно лежит в `target`.
    InvalidInput,
    /// На сервере нет ни Docker, ни Podman, или служба не отвечает.
    Unavailable,
    /// Нет ни одной программы Compose.
    NoCompose,
    /// Программа действие не выполнила; объясняет только `detail`.
    Failed,
}

/// Отказ в действии с проектом.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComposeFailure {
    pub reason: ComposeReason,
    /// Имя проекта, службы, путь файла или недопустимое значение.
    pub target: String,
    /// Сообщение программы без изменений; пусто, если его нет.
    pub detail: String,
    /// Что изменит применение файлов; есть только у `Changed`.
    pub changes: Option<Box<ComposeChanges>>,
    /// Состояние проекта после неудачи.
    pub project: Option<Box<ComposeProject>>,
}

impl ComposeFailure {
    /// Отказ по собственной проверке приложения: текста программы в нём нет.
    pub(crate) fn new(reason: ComposeReason, target: &str) -> Self {
        Self {
            reason,
            target: target.to_string(),
            detail: String::new(),
            changes: None,
            project: None,
        }
    }

    /// Отказ с сообщением программы.
    pub(crate) fn with_detail(reason: ComposeReason, target: &str, detail: String) -> Self {
        Self {
            detail,
            ..Self::new(reason, target)
        }
    }
}
