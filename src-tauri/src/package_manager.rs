//! Что о менеджере пакетов нужно нескольким разделам: какой он и занят ли.
//!
//! Перезагрузка и очистка посреди чужой установки оставили бы систему
//! недоустановленной, поэтому о занятости спрашивают не только «Пакеты».
use serde::Serialize;

/// Менеджер пакетов, с которым умеет работать приложение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PackageManager {
    Apt,
    Apk,
}

/// Работает ли сейчас с пакетами какая-нибудь программа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum PackageWork {
    Idle,
    /// Работает; имя программы известно не всегда.
    Busy {
        program: Option<String>,
    },
    /// Сервер не показывает, кто держит замки.
    Unknown,
}

/// Общая часть скриптов: какой менеджер на сервере, занят ли он и прервана ли
/// его работа. Стоит перед каждым скриптом, которому это нужно.
pub(crate) const COMMON_SCRIPT: &str = include_str!("scripts/package_common.sh");

/// Менеджер, с которым приложение умеет работать, по слову скрипта. `None` —
/// чужой или никакой.
pub(crate) fn supported(word: &str) -> Option<PackageManager> {
    match word {
        "apt" => Some(PackageManager::Apt),
        "apk" => Some(PackageManager::Apk),
        _ => None,
    }
}

/// Занятость по строке функции `work`: «idle», «busy ПРОГРАММА» или «unknown».
pub(crate) fn work(line: &str) -> PackageWork {
    match line.split_once(' ') {
        Some(("busy", program)) => PackageWork::Busy {
            program: Some(program.trim().to_string()).filter(|program| !program.is_empty()),
        },
        _ if line == "busy" => PackageWork::Busy { program: None },
        _ if line == "idle" => PackageWork::Idle,
        _ => PackageWork::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Непонятная строка — «неизвестно», а не «свободен».
    #[test]
    fn the_word_of_the_script_is_read() {
        let busy = |program: Option<&str>| PackageWork::Busy {
            program: program.map(str::to_string),
        };
        assert_eq!(work("busy apt-get"), busy(Some("apt-get")));
        assert_eq!(work("busy "), busy(None));
        assert_eq!(work("busy"), busy(None));
        assert_eq!(work("idle"), PackageWork::Idle);
        for line in ["", "unknown", "idle now"] {
            assert_eq!(work(line), PackageWork::Unknown, "{line:?}");
        }
    }
}
