//! Типы очистки: что бэкенд отвечает интерфейсу и что получает от него. Пара к
//! ним — `models.ts`.

use crate::sudo::MeasureGap;
use serde::{Deserialize, Serialize};

/// Готовая очистка.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CleanupJob {
    /// Старые файлы журнала systemd, пока он больше `keep_megabytes`.
    Journal { keep_megabytes: u32 },
    /// Скачанные файлы пакетов.
    Packages,
    /// Образы без имени и кэш сборки.
    Containers,
}

/// Сколько места могут освободить очистки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupSizes {
    /// Почему не прочитано то, что закрыто для пользователя соединения.
    pub gap: Option<MeasureGap>,
    /// `None` — журнала systemd здесь нет или он не прочитан.
    pub journal_bytes: Option<u64>,
    /// Менеджер пакетов; пусто, если его нет или он не прочитан.
    pub manager: String,
    /// `None` — менеджер не хранит скачанное, не поддержан или не прочитан.
    pub packages_bytes: Option<u64>,
    /// `None` — на сервере нет ни Docker, ни Podman, или они не ответили.
    pub containers: Option<ContainerLeftovers>,
    /// Docker или Podman есть, но отвечает только root, а он недоступен.
    pub containers_closed: bool,
    /// Почему не ответили Docker и Podman; пусто, если их нет.
    pub containers_detail: String,
}

/// Что осталось от сборок и замен образов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerLeftovers {
    pub program: String,
    /// Сколько образов без имени; `None`, если программа не ответила.
    pub images: Option<u32>,
    /// Размер кэша сборки словами программы; `None`, если его нет.
    pub build_cache: Option<String>,
}

/// Чем закончилась очистка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CleanupOutcome {
    /// Журнал или файлы пакетов: занятое до и после.
    Measured { before_bytes: u64, after_bytes: u64 },
    /// Образы и кэш сборки: освобождённое словами программы.
    Containers {
        images_removed: Option<u32>,
        images_freed: Option<String>,
        cache_freed: Option<String>,
        /// Что программа не смогла удалить; пусто, если ошибок не было.
        problem: String,
    },
    /// Связь пропала раньше ответа. Очистка не повторяется.
    Unknown { detail: String },
}
