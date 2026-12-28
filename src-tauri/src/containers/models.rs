//! Типы контейнеров: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::container_items::Container;
use serde::{Deserialize, Serialize};

/// Чем кончилось действие, которое программа выполнила без ошибки.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum ContainerOutcome {
    /// Контейнер на месте, и вот его состояние.
    Present { container: Box<Container> },
    /// Контейнера больше нет: его удалили или он удалил себя сам.
    Gone,
    /// Действие выполнено, но состояние после него прочитать не удалось.
    /// Повторять его нельзя, поэтому это не ошибка.
    Unknown { detail: String },
}

/// Нагрузка одного работающего контейнера.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerLoad {
    /// Идентификатор, обычно сокращённый: начало полного.
    pub id: String,
    pub cpu_percent: Option<f64>,
    pub memory_percent: Option<f64>,
    pub memory_usage_bytes: Option<u64>,
    pub memory_limit_bytes: Option<u64>,
}

/// Весь список ресурсов одного вида.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceList<T> {
    /// Программа, которая ответила: `docker` или `podman`.
    pub runtime: String,
    pub items: Vec<T>,
    /// Записей больше предела чтения, и показаны не все.
    pub truncated: bool,
}

/// Метка образа. Образ с двумя метками занимает две записи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerImage {
    pub id: String,
    /// Имя без метки; `None` у безымянного образа.
    pub repository: Option<String>,
    pub tag: Option<String>,
    pub size_bytes: Option<u64>,
    /// Когда собран, секунды Unix.
    pub created_at: Option<i64>,
}

/// Том.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerVolume {
    pub name: String,
    pub driver: Option<String>,
    /// Папка тома на сервере.
    pub mountpoint: Option<String>,
    /// Пользуется ли томом хоть один контейнер, в том числе остановленный;
    /// `None` — программа этого не сообщила.
    pub in_use: Option<bool>,
}

/// Сеть.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerNetwork {
    pub id: String,
    pub name: String,
    pub driver: Option<String>,
    pub scope: Option<String>,
    /// Встроенная сеть: удалить её программа не даёт.
    pub builtin: bool,
}

/// Подключённая к контейнеру папка или том.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerMount {
    /// Имя тома или путь на сервере.
    pub source: String,
    pub destination: String,
    pub read_only: bool,
}

/// Сведения о контейнере. Значений переменных окружения здесь нет намеренно:
/// в них бывают пароли.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerProfile {
    pub container: Container,
    /// Точка входа и команда одной строкой.
    pub command: Option<String>,
    pub mounts: Vec<ContainerMount>,
    pub networks: Vec<String>,
    /// Имена переменных окружения.
    pub environment: Vec<String>,
    pub memory_limit_bytes: Option<u64>,
    pub cpu_limit: Option<String>,
    /// Последние строки журнала, stdout и stderr вместе; `None` — программа
    /// журнал не отдала, причина в `journal_error`.
    pub journal: Option<Vec<String>>,
    pub journal_error: Option<String>,
}

/// Действие с контейнером.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerAction {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Remove,
}

/// Вид ресурса, у которого есть имя и который можно создать или удалить.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResourceKind {
    Container,
    Image,
    Volume,
    Network,
}

/// Когда контейнер запускается снова сам.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RestartPolicy {
    #[default]
    No,
    Always,
    UnlessStopped,
    OnFailure,
}

/// Новый контейнер. Он всегда работает в фоне.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContainerDraft {
    pub image: String,
    pub name: String,
    /// Аргументы образа одной строкой, с кавычками как в оболочке.
    pub command: String,
    pub ports: Vec<String>,
    /// Записи `ИМЯ=значение`.
    pub environment: Vec<String>,
    pub volumes: Vec<String>,
    pub network: String,
    pub restart_policy: RestartPolicy,
    pub remove_on_exit: bool,
    pub memory: String,
    pub cpus: String,
}

/// Чем открыть терминал внутри контейнера: команда для сеанса на сервере.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerExec {
    pub command: String,
    /// Оболочка, которая нашлась в контейнере.
    pub shell: String,
}
