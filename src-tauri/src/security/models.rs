//! Типы обновлений безопасности: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::package_manager::PackageManager;
use crate::package_upgrades::SecurityUpdates;
use crate::process_group::SystemdUnit;
use crate::reboot_need::RebootNeed;
use crate::sudo::MeasureGap;
use serde::Serialize;

/// До какого дня выпуск поддерживают. Дни вида `ГГГГ-ММ-ДД` сообщает сам сервер;
/// `None` — он этого не знает.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseSupport {
    /// Название системы словами сервера; пусто, если его нет.
    pub release: String,
    pub ends: Option<String>,
    /// Конец продлённой поддержки, которая входит в сам дистрибутив (Debian LTS).
    pub extended_ends: Option<String>,
}

/// Что мешает обновлениям ставиться самим.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum AutoProblem {
    /// Нет программы `unattended-upgrade`.
    ProgramMissing,
    /// Установка обновлений выключена.
    SwitchedOff,
    /// Выключено всё расписание APT.
    PeriodicOff,
    /// Списки сами не обновляются: ставить было бы нечего.
    ListsOff,
    /// Таймер systemd не идёт или не включён.
    TimerOff { name: String },
    /// Нет ни systemd, ни работающего cron.
    CronStopped,
    /// Нет задания, которое запускало бы обновления.
    ScheduleMissing,
    /// В настройках APT нет источника исправлений.
    NoSource,
    /// Программе не разрешён ни один источник исправлений.
    SourcesExcluded,
}

/// Автоматические обновления APT.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdates {
    /// Программа, которая их ставит, есть.
    pub installed: bool,
    /// Действующие настройки их включают.
    pub switched_on: bool,
    /// Пусто — обновления ставятся сами.
    pub problems: Vec<AutoProblem>,
    /// Когда расписание последний раз закончило без ошибок, секунды эпохи Unix.
    pub last_run_at: Option<i64>,
    /// Перезагрузит ли сервер себя сам, если обновления этого просят.
    pub reboots: bool,
    /// Время суток для этого; `None` — сразу.
    pub reboot_time: Option<String>,
    /// Выпуски источников исправлений, которые программе не разрешены.
    pub skipped_sources: Vec<String>,
    /// Имена пакетов, которые она не обновляет: выражения, как в настройках.
    pub skipped_packages: Vec<String>,
    /// Имена, кроме которых она не обновляет ничего; пусто — любые.
    pub only_packages: Vec<String>,
}

/// Чем закончилось включение или выключение автоматических обновлений.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "status"
)]
pub enum AutoUpdatesOutcome {
    /// Настройки записаны, а состояние прочитано снова.
    Read {
        auto_updates: AutoUpdates,
        /// Файл, из-за которого записанное не подействовало.
        overridden_by: Option<String>,
    },
    /// Ответ потерян: записано ли, неизвестно.
    Unknown { detail: String },
}

/// Состояние защиты сервера.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityState {
    /// `None` — менеджер не поддерживается или его нет.
    pub manager: Option<PackageManager>,
    /// Имя менеджера словами сервера; пусто, если его нет.
    pub manager_name: String,
    /// `None` вместе с `manager`.
    pub updates: Option<SecurityUpdates>,
    pub support: ReleaseSupport,
    /// Есть только у APT.
    pub auto_updates: Option<AutoUpdates>,
    pub reboot: RebootNeed,
    /// Часы сервера в секундах эпохи Unix: по ним считается возраст.
    pub now: Option<i64>,
}

/// Кто запустил программу со старыми файлами.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum OutdatedOwner {
    /// Служба systemd: её можно перезапустить.
    Service { unit: SystemdUnit },
    /// Первый процесс и то, что без него не перезапустить: поможет перезагрузка.
    System,
    /// Сеанс пользователя: поможет новый вход.
    Session,
    /// Владелец неизвестен: на сервере нет systemd или программа запущена не им.
    Other,
}

/// Программа, которая работает с файлами, заменёнными при обновлении.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutdatedProgram {
    pub owner: OutdatedOwner,
    pub name: String,
    pub processes: u32,
    pub files: Vec<String>,
}

/// Все такие программы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutdatedPrograms {
    /// Прочитаны ли все процессы. Если нет, пустой список ничего не значит.
    pub complete: bool,
    /// Почему чужие процессы не прочитаны от root.
    pub gap: Option<MeasureGap>,
    pub programs: Vec<OutdatedProgram>,
}
