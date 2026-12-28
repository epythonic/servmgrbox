//! Типы служб systemd: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use serde::{Deserialize, Serialize};

/// Загружен ли юнит службы и почему нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoadState {
    Loaded,
    /// Файла юнита нет; служба в списке только потому, что упала.
    NotFound,
    Masked,
    /// Файл юнита есть, но прочитать его systemd не смог.
    Error,
    /// Слово, которого приложение не знает.
    Other,
}

/// Что служба делает сейчас.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActiveState {
    Active,
    Inactive,
    Failed,
    Activating,
    Deactivating,
    Reloading,
    /// Слово, которого приложение не знает.
    Other,
}

/// Запускается ли служба при загрузке сервера и можно ли этим управлять.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Autostart {
    Enabled,
    Disabled,
    /// Включить и выключить нельзя: у юнита нет раздела установки (`static`),
    /// он создан другим (`indirect`, `alias`, `generated`) или временный.
    Unmanaged,
    Masked,
    /// Включён до перезагрузки сервера.
    Runtime,
    /// Слово, которого приложение не знает; оно лежит в `autostart_raw`.
    Other,
}

/// Служба systemd в списке. Чего сервер не сообщил, того в записи нет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceUnit {
    pub name: String,
    pub description: Option<String>,
    pub load: LoadState,
    pub active: ActiveState,
    /// Подсостояние как его назвал systemd (`running`, `exited`, `dead`…):
    /// их набор зависит от вида службы.
    pub sub: String,
    pub autostart: Option<Autostart>,
    /// Состояние файла юнита словом systemd, когда `autostart` — `Other`.
    pub autostart_raw: Option<String>,
    /// Через эту службу приложение подключено к серверу: остановить или
    /// выключить её значит потерять доступ.
    pub guards_access: bool,
}

/// Все службы сервера: упавшие первыми.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceList {
    pub units: Vec<ServiceUnit>,
    /// Служб больше предела чтения: показаны не все.
    pub truncated: bool,
}
