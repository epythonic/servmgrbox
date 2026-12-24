//! Причина отказа в чтении или изменении crontab.
//!
//! Причину назначает приложение: по своей проверке или по коду, с которым
//! закончился его скрипт, но не по тексту сервера. Интерфейс пишет объяснение
//! на своём языке, а сообщение сервера показывает рядом как есть.

use crate::cron_schedule::{FieldName, ScheduleError, ScheduleHint};
use crate::ssh::CRON_FAILED;
use serde::{Deserialize, Serialize};

/// Почему crontab не прочитан или не изменён.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum CronReason {
    /// В расписании не пять полей.
    FieldCount,
    /// Неизвестное сокращение; оно в `target`.
    Nickname,
    /// Значение поля `field`; само оно в `target`, совет в `hint`.
    Field,
    /// Команда пуста или не помещается в одну строку.
    Command,
    /// В строке задачи есть байты не в UTF-8: правка испортила бы их.
    NotText,
    /// Задача из системного файла: здесь они только показываются.
    ReadOnly,
    /// На сервере нет программы `crontab`.
    NoCrontab,
    /// Сервер не отдал crontab пользователя.
    Unreadable,
    /// Crontab больше, чем приложение готово править.
    TooLarge,
    /// Не хватает программ, без которых замена небезопасна.
    MissingTool,
    /// Новый crontab не доставлен целиком; ничего не изменено.
    NotSent,
    /// `crontab` не принял новый текст; ничего не изменено.
    Rejected,
    /// Установка сорвалась, прежний crontab возвращён.
    Restored,
    /// Установка сорвалась, и прежний crontab вернуть не удалось; путь его
    /// копии в `target`.
    Damaged,
    /// Связь прервалась во время установки: исход неизвестен.
    Unknown,
}

/// Отказ в чтении или изменении crontab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CronFailure {
    pub reason: CronReason,
    /// Значение, на которое указывает причина; пусто, если его нет.
    pub target: String,
    /// Сообщение сервера без изменений; пусто, если его нет.
    pub detail: String,
    pub field: Option<FieldName>,
    pub hint: Option<ScheduleHint>,
}

impl CronFailure {
    /// Отказ, которому хватает причины.
    pub(crate) fn new(reason: CronReason) -> Self {
        Self::with_detail(reason, String::new())
    }

    /// Отказ с сообщением сервера.
    pub(crate) fn with_detail(reason: CronReason, detail: String) -> Self {
        Self {
            reason,
            target: String::new(),
            detail,
            field: None,
            hint: None,
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду. Всё
    /// остальное лежит внутри JSON и сменить причину не может.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{CRON_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(CRON_FAILED)?).ok()
    }
}

impl From<ScheduleError> for CronFailure {
    fn from(error: ScheduleError) -> Self {
        match error {
            ScheduleError::FieldCount => Self::new(CronReason::FieldCount),
            ScheduleError::Nickname { value } => Self {
                target: value,
                ..Self::new(CronReason::Nickname)
            },
            ScheduleError::Field { field, value, hint } => Self {
                target: value,
                field: Some(field),
                hint,
                ..Self::new(CronReason::Field)
            },
        }
    }
}
