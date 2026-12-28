//! Что можно обновить на сервере, какие из обновлений закрывают уязвимости и
//! насколько свежи сведения об этом. Общий слой «Пакетов» и «Обновлений
//! безопасности»: число исправлений в двух разделах должно быть одно.
//!
//! `apt list` называет источник только самой новой версии. Если поверх
//! исправления вышла обычная версия, слова `-security` в нём уже нет, поэтому
//! исправления приходят отдельной частью: их скрипт находит в таблице
//! `apt-cache policy`.

use crate::package_manager::PackageManager;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Можно ли верить списку исправлений безопасности.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SecurityAnswer {
    /// Списки загружены, источник исправлений среди них есть.
    Known,
    /// Менеджер не говорит, что закрывает уязвимости (`apk`).
    Untold,
    /// Сервер ни разу не загружал списки репозиториев.
    NoLists,
    /// Источника исправлений нет в настройках APT.
    NoSource,
    /// Обновления прочитать не удалось; почему — в `detail`.
    Unread,
}

/// Исправление, которое ждёт установки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingFix {
    pub name: String,
    pub from: String,
    pub to: String,
    /// Администратор удержал пакет: само оно не поставится.
    pub held: bool,
}

/// Исправления безопасности и основания для ответа о них.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityUpdates {
    pub answer: SecurityAnswer,
    pub fixes: Vec<WaitingFix>,
    /// Сколько ещё обновлений, не относящихся к безопасности. У `apk` — все.
    pub others: usize,
    /// Секунды эпохи Unix; `None` — списков нет.
    pub lists_updated_at: Option<i64>,
    /// Когда источник исправлений менялся последний раз; `None` — неизвестно.
    pub source_changed_at: Option<i64>,
    /// Слова менеджера: предупреждения или причина сбоя.
    pub detail: String,
}

/// Чтение обновлений; стоит после `package_common.sh`. Его проверяют сценарии в
/// `scripts/packages/`.
pub(crate) const SCRIPT: &str = include_str!("scripts/package_upgrades.sh");

/// Обновление установленного пакета.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Upgrade {
    pub name: String,
    pub from: String,
    pub version: String,
    /// Закрывает ли оно уязвимость; `None` — менеджер этого не говорит.
    pub security: Option<bool>,
}

/// Ответ сервера об обновлениях.
#[derive(Debug, Default)]
pub(crate) struct Upgrades {
    pub list: Vec<Upgrade>,
    /// Менеджер ответил, и ответ понят целиком. Без списков репозиториев это
    /// ещё не значит, что обновлений нет.
    pub read: bool,
    /// Предупреждения менеджера или причина, по которой прочитать не удалось.
    pub detail: String,
    /// Когда обновлялись списки репозиториев; `None` — их на сервере нет.
    pub lists_updated_at: Option<i64>,
    /// Пакеты, которые администратор удерживает на текущей версии.
    pub held: HashSet<String>,
}

impl Upgrades {
    /// Известно ли, что можно обновить.
    pub(crate) fn known(&self) -> bool {
        self.read && self.lists_updated_at.is_some()
    }
}

/// Имя для команд: архитектура называется, только если она чужая серверу.
pub(crate) fn full_name(name: &str, architecture: &str, native: &str) -> String {
    if architecture == native || architecture == "all" || architecture.is_empty() {
        name.to_string()
    } else {
        format!("{name}:{architecture}")
    }
}

/// Закрывает ли уязвимость пакет из этих источников: и Debian, и Ubuntu держат
/// такие обновления в выпуске со словом `-security`.
pub(crate) fn is_security(origins: &str) -> bool {
    origins.contains("-security")
}

/// Делит `имя-версия-rN` на имя и версию: версия — два последних куска.
pub(crate) fn split_version(package: &str) -> Option<(&str, &str)> {
    let release = package.rfind('-')?;
    let version = package[..release].rfind('-')?;
    let (name, rest) = (&package[..version], &package[version + 1..]);
    (!name.is_empty() && rest.starts_with(|sign: char| sign.is_ascii_digit()))
        .then_some((name, rest))
}

/// Разбирает строку `apt list --upgradable`:
/// `имя/выпуск,выпуск версия архитектура [upgradable from: версия]`.
fn apt_upgrade(line: &str, native: &str) -> Option<Upgrade> {
    let (package, from) = line.split_once(" [upgradable from: ")?;
    let (name, rest) = package.split_once('/')?;
    let words: Vec<&str> = rest.split(' ').collect();
    let &[origins, version, architecture] = words.as_slice() else {
        return None;
    };
    Some(Upgrade {
        name: full_name(name, architecture, native),
        from: from.trim_end_matches(']').to_string(),
        version: version.to_string(),
        security: Some(is_security(origins)),
    })
}

/// Слова `apt`, которые к списку обновлений не относятся. Предупреждения о
/// самом выводе пользователю не нужны, а о репозиториях — нужны.
fn apt_remark(line: &str) -> Option<Option<&str>> {
    if line.trim().is_empty() || line.starts_with("Listing") || line.starts_with("WARNING: apt ") {
        return Some(None);
    }
    (line.starts_with("W: ") || line.starts_with("N: ")).then_some(Some(line))
}

/// Разбирает строку `apk list --upgradable`:
/// `имя-версия архитектура {исходник} (лицензия) [upgradable from: имя-версия]`.
fn apk_upgrade(line: &str) -> Option<Upgrade> {
    let (_, from) = line.split_once(" [upgradable from: ")?;
    let (name, version) = split_version(line.split(' ').next()?)?;
    Some(Upgrade {
        name: name.to_string(),
        from: split_version(from.trim_end_matches(']'))?.1.to_string(),
        version: version.to_string(),
        security: None,
    })
}

/// Слова apk, которые к списку обновлений не относятся; предупреждение о
/// репозитории возвращается, чтобы его показать.
fn apk_remark(line: &str) -> Option<Option<&str>> {
    if line.trim().is_empty() {
        return Some(None);
    }
    line.starts_with("WARNING: ").then_some(Some(line))
}

/// Разбирает список обновлений и предупреждения рядом с ним. Ошибка — строка,
/// которую приложение не поняло: лучше признаться, что обновления неизвестны,
/// чем потерять одно из них.
fn list_of(
    lines: &[&str],
    manager: PackageManager,
    native: &str,
) -> Result<(Vec<Upgrade>, Vec<String>), String> {
    let mut upgrades = Vec::new();
    let mut remarks = Vec::new();
    for line in lines {
        let (upgrade, remark) = match manager {
            PackageManager::Apt => (apt_upgrade(line, native), apt_remark(line)),
            PackageManager::Apk => (apk_upgrade(line), apk_remark(line)),
        };
        match (upgrade, remark) {
            (Some(upgrade), _) => upgrades.push(upgrade),
            (None, Some(remark)) => remarks.extend(remark.map(str::to_string)),
            (None, None) => return Err((*line).to_string()),
        }
    }
    Ok((upgrades, remarks))
}

/// Читает части `package_upgrades.sh` из ответа скрипта.
pub(crate) fn read(parts: &HashMap<&str, Vec<&str>>, manager: PackageManager) -> Upgrades {
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let native = lines("native").first().copied().unwrap_or_default();
    let (mut list, detail, read) = match parts.get("failed") {
        Some(answer) => (Vec::new(), answer.join("\n"), false),
        // Нет и списка — скрипт оборвался: это тоже не «обновлений нет».
        None if !parts.contains_key("upgrades") => (Vec::new(), String::new(), false),
        None => match list_of(lines("upgrades"), manager, native) {
            Ok((list, remarks)) => (list, remarks.join("\n"), true),
            Err(line) => (Vec::new(), line, false),
        },
    };
    let fixes: HashSet<&str> = lines("fixes").iter().copied().collect();
    for upgrade in &mut list {
        if fixes.contains(upgrade.name.as_str()) {
            upgrade.security = Some(true);
        }
    }
    Upgrades {
        list,
        read,
        detail: detail.trim().to_string(),
        lists_updated_at: lines("lists").first().and_then(|time| time.parse().ok()),
        held: lines("held").iter().map(ToString::to_string).collect(),
    }
}

/// Можно ли верить списку исправлений. «Их нет» — это ответ, только если списки
/// загружены и среди них есть источник исправлений.
fn answer_of(upgrades: &Upgrades, manager: PackageManager, sources: usize) -> SecurityAnswer {
    if !upgrades.read {
        SecurityAnswer::Unread
    } else if upgrades.lists_updated_at.is_none() {
        SecurityAnswer::NoLists
    } else if manager == PackageManager::Apk {
        SecurityAnswer::Untold
    } else if sources == 0 {
        SecurityAnswer::NoSource
    } else {
        SecurityAnswer::Known
    }
}

/// Исправления безопасности по частям `package_upgrades.sh` и `sources`: что
/// ждёт установки и можно ли верить ответу «ничего».
pub(crate) fn security_updates(
    parts: &HashMap<&str, Vec<&str>>,
    manager: PackageManager,
) -> SecurityUpdates {
    let found = read(parts, manager);
    let sources = parts.get("sources").map(Vec::as_slice).unwrap_or_default();
    let answer = answer_of(&found, manager, sources.len());
    let all = found.list.len();
    let fixes: Vec<WaitingFix> = found
        .list
        .into_iter()
        .filter(|upgrade| upgrade.security == Some(true))
        .map(|upgrade| WaitingFix {
            held: found.held.contains(&upgrade.name),
            name: upgrade.name,
            from: upgrade.from,
            to: upgrade.version,
        })
        .collect();
    SecurityUpdates {
        answer,
        others: all - fixes.len(),
        fixes,
        lists_updated_at: found.lists_updated_at,
        source_changed_at: sources.iter().filter_map(|time| time.parse().ok()).max(),
        detail: found.detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script_output::sections;

    /// Строки сняты в Ubuntu 22.04 и 25.10.
    #[test]
    fn upgrades_of_apt_are_read() {
        let line = "libc6/jammy-updates,jammy-security 2.35-0ubuntu3.20 arm64 [upgradable from: 2.35-0ubuntu3.19]";
        assert_eq!(
            apt_upgrade(line, "arm64"),
            Some(Upgrade {
                name: "libc6".to_string(),
                from: "2.35-0ubuntu3.19".to_string(),
                version: "2.35-0ubuntu3.20".to_string(),
                security: Some(true),
            })
        );
        let line = "dbus/stable 1:1.16.2-1 i386 [upgradable from: 1:1.16.1-1]";
        let read = apt_upgrade(line, "amd64").unwrap();
        assert_eq!(
            (read.name.as_str(), read.security),
            ("dbus:i386", Some(false))
        );
        for odd in ["Listing...", "", "curl 1 [upgradable from: 0]", "a/b c"] {
            assert_eq!(apt_upgrade(odd, "arm64"), None, "{odd}");
        }
    }

    /// Слова `apt` отличаются от непонятных строк.
    #[test]
    fn remarks_of_apt_are_told_from_unknown_lines() {
        assert_eq!(apt_remark("Listing..."), Some(None));
        assert_eq!(
            apt_remark(
                "WARNING: apt does not have a stable CLI interface. Use with caution in scripts."
            ),
            Some(None)
        );
        assert_eq!(apt_remark("W: no key"), Some(Some("W: no key")));
        assert_eq!(apt_remark("curl 1 2 3"), None);
    }

    /// Строки сняты в Alpine 3.20 и 3.25.
    #[test]
    fn upgrades_of_apk_are_read() {
        let line = "busybox-binsh-1.38.0-r13 aarch64 {busybox} (GPL-2.0-only) [upgradable from: busybox-binsh-1.38.0-r9]";
        let read = apk_upgrade(line).unwrap();
        assert_eq!(
            (read.name.as_str(), read.version.as_str(), read.security),
            ("busybox-binsh", "1.38.0-r13", None)
        );
        assert_eq!(read.from, "1.38.0-r9");
        for odd in [
            "",
            "musl-1.2.5-r4 aarch64 {musl} (MIT) [installed]",
            "x [upgradable from: y]",
        ] {
            assert_eq!(apk_upgrade(odd), None, "{odd}");
        }
        assert_eq!(
            apk_remark("WARNING: opening x: No such file"),
            Some(Some("WARNING: opening x: No such file"))
        );
        assert_eq!(apk_remark("ERROR: x"), None);
    }

    /// Имя с цифрами и дефисами не путается с версией.
    #[test]
    fn a_version_is_split_from_the_name() {
        for (package, name, version) in [
            ("7zip-doc-26.06-r0", "7zip-doc", "26.06-r0"),
            ("openssh-10.6_p2-r0", "openssh", "10.6_p2-r0"),
            ("lua5.1-resty-dns-0.18-r3", "lua5.1-resty-dns", "0.18-r3"),
        ] {
            assert_eq!(split_version(package), Some((name, version)));
        }
        for odd in ["", "curl", "curl-r0", "a-b-c", "-1-r0"] {
            assert_eq!(split_version(odd), None, "{odd}");
        }
    }

    /// Исправление, поверх которого вышла обычная версия, остаётся исправлением;
    /// у пакета чужой архитектуры отметка своя.
    #[test]
    fn a_fix_under_a_newer_version_is_still_a_fix() {
        let output = "M native\namd64\nM upgrades\nadsys/noble-updates 3 amd64 [upgradable from: 1]\nzlib1g/noble-updates 3 amd64 [upgradable from: 1]\nzlib1g/noble-updates 3 i386 [upgradable from: 1]\nM fixes\nadsys\nzlib1g:i386\nM held\nadsys\nM lists\n5\n";
        let read = read(&sections(output, "M"), PackageManager::Apt);
        let marks: Vec<_> = read.list.iter().map(|one| one.security).collect();
        assert_eq!(marks, [Some(true), Some(false), Some(true)]);
        assert!(read.known() && read.held.contains("adsys"));
    }

    /// Оборванный ответ, отказ менеджера и отсутствие списков — не «обновлений
    /// нет».
    #[test]
    fn an_answer_without_a_list_is_not_an_empty_list() {
        for output in [
            "M native\namd64\n",
            "M failed\nE: Malformed entry\nM lists\n5\n",
            "M upgrades\nListing...\nM lists\nmissing\n",
            "M upgrades\nsomething new\nM lists\n5\n",
        ] {
            let read = read(&sections(output, "M"), PackageManager::Apt);
            assert!(!read.known(), "{output}");
        }
    }
}
