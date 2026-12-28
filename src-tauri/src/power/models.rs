//! Типы перезагрузки и выключения: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::package_manager::PackageWork;
use crate::reboot_need::RebootNeed;
use crate::ssh_config_check::SshConfigVerdict;
use serde::{Deserialize, Serialize};

/// Что сделать с питанием сервера.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PowerKind {
    Reboot,
    PowerOff,
}

/// Назначенное на сервере, кем бы оно ни было назначено.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerPlan {
    /// Вид; `None` — незнакомый приложению, его имя в `word`.
    pub kind: Option<PowerKind>,
    /// Вид словом logind.
    pub word: String,
    /// Срок в микросекундах Unix по часам сервера.
    pub at_micros: u64,
    /// Сообщение тому, кто работает на сервере; пусто, если его нет.
    pub message: String,
}

/// Что известно о назначенном.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum PlanReading {
    Planned {
        plan: PowerPlan,
    },
    Nothing,
    /// Узнать не у кого: срок на этом сервере держит не logind.
    Unknown,
}

/// Признак загрузки: у новой загрузки он другой.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootSign {
    /// `boot_id` ядра. В контейнере он общий с хозяином.
    pub boot_id: String,
    /// Когда запущен PID 1, в тактах ядра; пусто, если сервер это скрывает.
    pub init_started: String,
}

/// Кто работает на сервере за терминалом.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedIn {
    pub name: String,
    pub terminal: String,
    /// Откуда подключён; пусто, если сервер не сказал.
    pub from: String,
}

/// Программа, которая просит не выключать сервер.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShutdownHolder {
    pub who: String,
    pub why: String,
}

/// Запустится ли служба доступа сама.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccessAutostart {
    Yes,
    No,
    Unknown,
}

/// Всё, что нужно знать до перезагрузки или выключения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerState {
    /// Часы сервера, секунды Unix.
    pub server_time: i64,
    pub boot: BootSign,
    /// Может ли сервер держать срок.
    pub keeps_time: bool,
    pub plan: PlanReading,
    /// Обычным пользователям вход уже закрыт.
    pub login_closed: bool,
    /// `None` — сервер не умеет этого сказать.
    pub people: Option<Vec<SignedIn>>,
    pub holders: Vec<ShutdownHolder>,
    pub work: PackageWork,
    /// Установка пакетов оборвана.
    pub interrupted: bool,
    /// Служба, через которую пришло соединение; `None`, если не узнать.
    pub access_unit: Option<String>,
    pub autostart: AccessAutostart,
    pub reboot: RebootNeed,
}

/// Вернётся ли доступ к серверу после перезагрузки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessForecast {
    pub config: SshConfigVerdict,
    pub access_unit: Option<String>,
    pub autostart: AccessAutostart,
}

/// Просьба перезагрузить или выключить сервер.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerRequest {
    pub kind: PowerKind,
    /// Через сколько минут; `None` — сразу.
    pub minutes: Option<u32>,
    /// Пользователь согласен, что доступ к серверу может пропасть.
    #[serde(default)]
    pub access_loss_accepted: bool,
}

/// Чем закончилась просьба.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum PowerOutcome {
    /// Назначено: это прочитано с сервера.
    Planned { state: Box<PowerState> },
    /// Сервер начал перезагрузку или выключение, связь с ним прервётся.
    Started,
    /// Связь пропала раньше ответа. Команда не повторяется.
    Unknown { detail: String },
}
