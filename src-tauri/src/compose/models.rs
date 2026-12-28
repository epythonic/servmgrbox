//! Типы проектов Compose: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::container_items::Container;
use serde::{Deserialize, Serialize};

/// Проект Compose, как его называет интерфейс.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ComposeTarget {
    /// Запущенный: у него на сервере есть контейнеры.
    Known { name: String },
    /// Ещё не запущенный: полный путь его основного файла.
    File { path: String },
}

/// Запущенный проект Compose. Имя, папка и файлы записала программа, когда его
/// запускали.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeProject {
    pub name: String,
    /// Папка проекта; `None` — метки её не называют.
    pub directory: Option<String>,
    /// Полные пути файлов по порядку слияния.
    pub files: Vec<String>,
    /// Контейнеры проекта называют разные файлы: часть создана иначе.
    pub mixed_files: bool,
    /// Службы, у которых есть контейнеры, по имени.
    pub services: Vec<ComposeService>,
}

/// Служба запущенного проекта.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeService {
    pub name: String,
    /// Копии службы по номеру; есть хотя бы одна.
    pub containers: Vec<Container>,
}

/// Запущенные проекты сервера.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeList {
    /// Программа Compose; `None` — её на сервере нет.
    pub program: Option<String>,
    /// Программа умеет останавливать и удалять проект без его файлов.
    pub by_name: bool,
    pub projects: Vec<ComposeProject>,
    /// Контейнеров больше предела чтения, и показаны не все.
    pub truncated: bool,
}

/// Папка с файлом Compose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeFolder {
    pub directory: String,
    /// Основной файл: по нему проект называют до запуска.
    pub path: String,
    /// Другие файлы Compose в той же папке.
    pub others: Vec<String>,
}

/// Итог поиска файлов Compose на диске.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeSearch {
    pub folders: Vec<ComposeFolder>,
    /// Папки, в которых искали.
    pub roots: Vec<String>,
    /// Поиск прерван по сроку, или файлов больше предела.
    pub truncated: bool,
}

/// Служба, как она описана в файлах проекта. Значений переменных здесь нет
/// намеренно: в них бывают пароли.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeDefinition {
    pub name: String,
    pub image: Option<String>,
    /// Образ собирается из папки проекта.
    pub built: bool,
    pub depends_on: Vec<String>,
    /// Имена переменных окружения.
    pub environment: Vec<String>,
    /// Сколько копий назначено; `None` — одна.
    pub replicas: Option<u32>,
}

/// Что изменит применение файлов проекта. Службы названы по имени.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeChanges {
    /// Программа позволяет узнать пересоздаваемые службы заранее.
    pub predictable: bool,
    /// Службы, контейнеров которых не хватает.
    pub created: Vec<String>,
    /// Службы, контейнеры которых будут удалены и созданы заново.
    pub recreated: Vec<String>,
    /// Службы, у которых копий больше, чем назначено: лишние будут удалены.
    pub reduced: Vec<String>,
    /// Службы с контейнерами, которых в файлах нет. Применение их не трогает.
    pub unlisted: Vec<String>,
}

/// Сведения о проекте из его файлов.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeProfile {
    /// Имя проекта; `None` — программа не сообщила его до запуска.
    pub name: Option<String>,
    pub services: Vec<ComposeDefinition>,
    pub changes: ComposeChanges,
}

/// Действие с проектом или с одной его службой.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComposeAction {
    /// Применить файлы: создать недостающее и пересоздать изменившееся.
    Up,
    Start,
    Stop,
    Restart,
    /// Скачать образы, ничего не перезапуская.
    Pull,
    /// Собрать образы и применить файлы.
    Rebuild,
    /// Удалить контейнеры и сети. Тома остаются.
    Down,
    /// Задать число копий службы.
    Scale,
}

/// Просьба о действии Compose.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeActionRequest {
    pub target: ComposeTarget,
    pub action: ComposeAction,
    /// Служба; `None` — весь проект.
    pub service: Option<String>,
    /// Число копий для `Scale`.
    pub replicas: Option<u32>,
    /// Службы, на пересоздание которых согласился пользователь.
    #[serde(default)]
    pub agreed: Vec<String>,
    /// Пользователю показали точный список изменений, а не предупреждение, что
    /// предсказать их нельзя.
    #[serde(default)]
    pub foretold: bool,
}

/// Чем кончилось действие, которое программа выполнила без ошибки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum ComposeOutcome {
    /// Проект на месте, и вот состояние его служб.
    Present { project: Box<ComposeProject> },
    /// Контейнеров у проекта больше нет.
    Gone,
    /// Действие выполнено, но состояние после него прочитать не удалось.
    /// Повторять его нельзя, поэтому это не ошибка.
    Unknown { detail: String },
}
