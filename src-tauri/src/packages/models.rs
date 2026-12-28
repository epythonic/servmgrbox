//! Типы пакетов: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::package_manager::{PackageManager, PackageWork};
use crate::reboot_need::RebootNeed;
use serde::{Deserialize, Serialize};

/// Новая версия установленного пакета.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageUpgrade {
    pub version: String,
    /// Закрывает ли обновление уязвимость; `None` — менеджер этого не говорит.
    pub security: Option<bool>,
}

/// Установленный пакет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    /// Имя, которое понимает менеджер: у пакета чужой архитектуры — вместе с
    /// ней (`libc6:armhf`).
    pub name: String,
    pub version: String,
    pub architecture: String,
    pub description: String,
    /// Администратор удержал пакет на этой версии.
    pub held: bool,
    pub upgrade: Option<PackageUpgrade>,
}

/// Состояние пакетов сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageState {
    pub manager: PackageManager,
    pub packages: Vec<Package>,
    /// Прочитаны ли обновления. Если нет, то отсутствие `upgrade` у пакета
    /// ничего не значит.
    pub upgrades_known: bool,
    /// Что менеджер сказал о репозиториях; пусто, если всё в порядке.
    pub detail: String,
    /// Когда сервер обновлял списки репозиториев, секунды Unix; `None` — ни
    /// разу.
    pub lists_updated_at: Option<i64>,
    pub work: PackageWork,
    /// Ненастроенные пакеты. Пусто, пока с пакетами кто-то работает.
    pub unfinished: Vec<String>,
    /// Работа менеджера оборвана: без её окончания он ничего не изменит.
    pub interrupted: bool,
    /// Нужна ли серверу перезагрузка.
    pub reboot: RebootNeed,
}

/// Пакет, найденный в репозиториях.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundPackage {
    pub name: String,
    pub description: String,
}

/// Итог поиска в репозиториях.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageSearch {
    pub packages: Vec<FoundPackage>,
    /// Найдено больше, чем показано.
    pub more: bool,
}

/// Сведения о пакете из репозитория или из базы установленных.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageDetails {
    pub version: String,
    /// Полное описание, абзацы разделены пустой строкой.
    pub description: String,
    pub homepage: Option<String>,
    pub installed_bytes: Option<u64>,
    pub depends: Vec<String>,
}

/// Что сделать с пакетами.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum PackageChange {
    Install {
        name: String,
    },
    Remove {
        name: String,
    },
    Upgrade {
        name: String,
    },
    /// Обновить всё, что можно, ничего не удаляя.
    UpgradeAll,
    /// Обновить только пакеты с исправлениями безопасности и то, без чего они не
    /// обновятся. Есть только у APT.
    UpgradeSecurity,
    /// Довести до конца оборванную установку.
    Finish,
}

/// Пакет в плане изменения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedPackage {
    pub name: String,
    /// Версия сейчас; `None` у нового пакета.
    pub from: Option<String>,
    /// Версия после изменения; `None` у удаляемого.
    pub to: Option<String>,
    pub security: Option<bool>,
}

/// Пакет, который «Обновить всё» оставит на прежней версии.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StayingPackage {
    pub name: String,
    pub held: bool,
}

/// План изменения: что с пакетами сделает менеджер сервера.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackagePlan {
    pub installs: Vec<PlannedPackage>,
    pub upgrades: Vec<PlannedPackage>,
    pub removals: Vec<PlannedPackage>,
    pub staying: Vec<StayingPackage>,
    /// Менеджер сначала обновит себя, и состав обновлений может измениться.
    pub approximate: bool,
    /// Не удалось узнать, какому пакету принадлежит SSH-сервер или оболочка:
    /// удаление может отрезать доступ.
    pub access_unknown: bool,
    pub download_bytes: Option<u64>,
    /// Строки менеджера, из которых собран план. С ними сервер сверяет план
    /// перед самым изменением.
    pub lines: Vec<String>,
}

/// Чем закончилось изменение пакетов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "status"
)]
pub enum PackageOutcome {
    /// Состояние пакетов такое, как обещал план.
    Done {
        /// Файлы с новой версией настроек рядом с изменёнными
        /// администратором; `None` — ответ сервера потерян.
        new_settings: Option<Vec<String>>,
    },
    /// Сделано не всё: `remaining` не установлены, не обновлены, не удалены
    /// или не настроены.
    Partly {
        remaining: Vec<String>,
        /// Последние строки ответа менеджера.
        detail: String,
        new_settings: Option<Vec<String>>,
    },
    /// Приложение перестало ждать, а менеджер на сервере ещё работает.
    Continues,
    /// Узнать, что стало с пакетами, не удалось.
    Unknown { detail: String },
}

/// Итог обновления списков репозиториев.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListsRefresh {
    /// Загружены ли списки всех репозиториев.
    pub complete: bool,
    /// Ответ менеджера, если не всех.
    pub detail: String,
}
