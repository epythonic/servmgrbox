//! Типы описи серверов: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::container_items::ContainerState;
use crate::process_group::ContainerEngine;
use crate::socket_items::SocketProtocol;
use crate::ssh::ConnectionFailure;
use crate::unit_list::{ActiveState, Autostart};
use serde::{Deserialize, Serialize};

/// Часть описи сервера: каждая читается отдельно и помнит своё время.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InventoryPart {
    System,
    Containers,
    Services,
    Ports,
    Sites,
}

/// Контейнер в описи. Переменных окружения и меток здесь нет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryContainer {
    pub name: String,
    pub image: String,
    pub state: ContainerState,
    /// Проект Compose, который создал контейнер.
    pub project: Option<String>,
    /// Имена сайтов из правил Traefik в его метках.
    pub sites: Vec<String>,
}

/// Служба systemd в описи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryService {
    pub name: String,
    pub active: ActiveState,
    pub autostart: Option<Autostart>,
}

/// Открытый порт в описи. Чьё он, известно не всегда.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryPort {
    pub port: u16,
    pub protocol: SocketProtocol,
    pub address: String,
    pub program: Option<String>,
    pub unit: Option<String>,
    /// Порт держит контейнер.
    pub engine: Option<ContainerEngine>,
    /// Когда узнали программу, если это было раньше самого порта: её назвал root,
    /// а последнее чтение шло без него.
    pub program_read_at: Option<i64>,
}

/// Веб-сервер, настройки которого приложение умеет читать.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebServer {
    Nginx,
    Apache,
}

/// Имя сайта и чьи настройки его называют. Ведёт ли имя на этот сервер, не
/// проверяется.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventorySite {
    pub name: String,
    pub server: WebServer,
}

/// Содержимое части описи; в этом же виде оно лежит в базе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "part",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InventoryContent {
    System {
        distro: Option<String>,
        architecture: Option<String>,
    },
    /// `None` — на сервере нет ни Docker, ни Podman.
    Containers {
        items: Option<Vec<InventoryContainer>>,
    },
    /// `None` — на сервере нет systemd.
    Services {
        items: Option<Vec<InventoryService>>,
    },
    Ports {
        items: Vec<InventoryPort>,
    },
    Sites {
        items: Vec<InventorySite>,
        /// Какие веб-серверы нашлись.
        servers: Vec<WebServer>,
        /// Сколько подключённых файлов настроек не открылось.
        unread_files: u32,
    },
}

impl InventoryContent {
    /// Какая это часть.
    pub fn part(&self) -> InventoryPart {
        match self {
            Self::System { .. } => InventoryPart::System,
            Self::Containers { .. } => InventoryPart::Containers,
            Self::Services { .. } => InventoryPart::Services,
            Self::Ports { .. } => InventoryPart::Ports,
            Self::Sites { .. } => InventoryPart::Sites,
        }
    }
}

/// Почему часть описи не прочитана.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InventoryGap {
    /// Без root этого не видно, а сама опись от root не читает.
    NeedsRoot,
    PasswordMissing,
    PasswordRejected,
    /// Сервер не ответил или ответил не целиком; его слова рядом.
    Failed,
}

/// Последняя неудача чтения части.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryFailure {
    /// Миллисекунды по часам приложения.
    pub at: i64,
    pub gap: InventoryGap,
    pub detail: String,
}

/// Чем закончился визит обхода к серверу. В том же виде неудача лежит в базе.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum VisitOutcome {
    /// Опись прочитана, хотя бы частью. Прочитанное в базе лежит отдельно.
    Read {
        #[serde(skip_deserializing)]
        records: Vec<InventoryRecord>,
    },
    /// Ключ этого или промежуточного сервера приложению незнаком или изменился:
    /// решать пользователю.
    HostKey {
        server_id: String,
        changed: bool,
    },
    /// Секреты для входа заперты.
    VaultLocked,
    /// Этот или промежуточный сервер отклонил вход в прошлый раз; новой попытки не
    /// было.
    RejectedBefore {
        server_id: String,
    },
    Failed {
        failure: ConnectionFailure,
    },
    /// Сервер был открыт, но его соединение потеряно или закрыто. Новый вход обход
    /// не начинал: он не готовился к нему и пользователя о нём не предупредил.
    Disconnected,
    /// Причина без кода, как есть.
    Broken {
        detail: String,
    },
}

/// Последний визит, который не удался.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VisitRecord {
    pub server_id: String,
    /// Миллисекунды по часам приложения.
    pub at: i64,
    pub outcome: VisitOutcome,
}

/// Что известно о визите к серверу до обхода.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VisitPlan {
    pub server_id: String,
    /// Сервер и его промежуточные, от него к этому компьютеру.
    pub way: Vec<String>,
    /// Пользователь к нему подключён: входить не нужно.
    pub open: bool,
    /// Вход на него или на промежуточный подписывает агент.
    pub agent: bool,
    /// Кто из них отклонил вход в прошлый раз.
    pub rejected_by: Option<String>,
}

/// Часть описи сервера: последнее известное и последняя неудача после него.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryRecord {
    pub server_id: String,
    pub part: InventoryPart,
    /// Когда прочитана, в миллисекундах по часам приложения; `None` — ни разу.
    pub read_at: Option<i64>,
    /// Прочитана от root по просьбе пользователя.
    pub as_root: bool,
    /// Уместилось и открылось всё.
    pub complete: bool,
    pub content: Option<InventoryContent>,
    pub failure: Option<InventoryFailure>,
}
