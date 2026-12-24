//! Причина отказа в действии с контейнером, образом, томом или сетью.
//!
//! Причину назначает приложение: по проверке до действия или по чтению после
//! него, но никогда по тексту программы — его мог напечатать сам контейнер.
//! Интерфейс пишет объяснение по коду на своём языке, а сообщение Docker или
//! Podman показывает рядом как есть.

use crate::models::Container;
use crate::ssh::CONTAINER_FAILED;
use serde::{Deserialize, Serialize};

/// Почему действие не выполнено или сведения не прочитаны.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ContainerReason {
    /// Такого контейнера, образа, тома или сети нет.
    NotFound,
    /// Ресурсом пользуется контейнер, или сам контейнер ещё работает.
    InUse,
    NameTaken,
    /// Значение, которое приложение не отправляет; оно лежит в `target`.
    InvalidInput,
    /// На сервере нет ни Docker, ни Podman, или служба не отвечает.
    Unavailable,
    /// Терминал возможен только в работающем контейнере.
    NotRunning,
    /// В контейнере нет ни одной известной оболочки.
    NoShell,
    /// Терминалу нужен прямой доступ к программе или sudo без пароля: ввести
    /// пароль за пользователя приложение в терминале не может.
    SudoPassword,
    /// Программа действие не выполнила; объясняет только `detail`.
    Failed,
}

/// Отказ в действии с ресурсом.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContainerFailure {
    pub reason: ContainerReason,
    /// Имя ресурса или недопустимое значение, как их прислал интерфейс.
    pub target: String,
    /// Сообщение программы без изменений; пусто, если его нет.
    pub detail: String,
    /// Состояние контейнера после неудачи. У создания это контейнер, который
    /// программа создала, но не запустила: например, порт занят.
    pub container: Option<Box<Container>>,
}

impl ContainerFailure {
    /// Отказ по собственной проверке приложения: текста программы в нём нет.
    pub(crate) fn new(reason: ContainerReason, target: &str) -> Self {
        Self {
            reason,
            target: target.to_string(),
            detail: String::new(),
            container: None,
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду. Всё
    /// остальное лежит внутри JSON и сменить причину не может.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк и чисел всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{CONTAINER_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(CONTAINER_FAILED)?).ok()
    }
}
