//! Слова APT и dpkg: состояние пакета, список обновлений, строки плана и
//! описание. Только разбор текста: команды стоят в `scripts/package_*.sh`.

use super::plan::Step;
use super::read::{Installed, Upgrade};
use crate::models::{PackageDetails, PlannedPackage};
use std::collections::HashMap;

/// Имя для команд: архитектура называется, только если она чужая серверу.
fn full_name(name: &str, architecture: &str, native: &str) -> String {
    if architecture == native || architecture == "all" || architecture.is_empty() {
        name.to_string()
    } else {
        format!("{name}:{architecture}")
    }
}

/// Разбирает строку `dpkg-query`. Состояние — три знака: чего хотели, что есть
/// и нужна ли переустановка. `None` — пакета нет или от него остались только
/// настройки.
pub(super) fn installed(line: &str, native: &str) -> Option<Installed> {
    let fields: Vec<&str> = line.splitn(5, '\t').collect();
    let &[name, architecture, version, status, description] = fields.as_slice() else {
        return None;
    };
    let mut signs = status.chars();
    let wanted = signs.next()?;
    let present = signs.next()?;
    let damaged = signs.next().is_some_and(|sign| sign == 'R');
    if matches!(present, 'n' | 'c') {
        return None;
    }
    Some(Installed {
        name: full_name(name, architecture, native),
        architecture: architecture.to_string(),
        version: version.to_string(),
        description: description.to_string(),
        held: wanted == 'h',
        unfinished: present != 'i' || damaged,
    })
}

/// Закрывает ли уязвимость пакет из этих источников: и Debian, и Ubuntu держат
/// такие обновления в выпуске со словом `-security`.
fn is_security(origins: &str) -> bool {
    origins.contains("-security")
}

/// Разбирает строку `apt list --upgradable`:
/// `имя/выпуск,выпуск версия архитектура [upgradable from: версия]`.
pub(super) fn upgrade(line: &str, native: &str) -> Option<Upgrade> {
    let (package, _) = line.split_once(" [upgradable from: ")?;
    let (name, rest) = package.split_once('/')?;
    let words: Vec<&str> = rest.split(' ').collect();
    let &[origins, version, architecture] = words.as_slice() else {
        return None;
    };
    Some(Upgrade {
        name: full_name(name, architecture, native),
        version: version.to_string(),
        security: Some(is_security(origins)),
    })
}

/// Слова `apt`, которые к списку обновлений не относятся. Предупреждения о
/// самом выводе пользователю не нужны, а о репозиториях — нужны.
pub(super) fn remark(line: &str) -> Option<Option<&str>> {
    if line.trim().is_empty() || line.starts_with("Listing") || line.starts_with("WARNING: apt ") {
        return Some(None);
    }
    (line.starts_with("W: ") || line.starts_with("N: ")).then_some(Some(line))
}

/// Разбирает строку плана: `Inst имя [версия] (версия источники [архитектура])`
/// или `Remv имя [версия]`. `None` — строка не того вида.
pub(super) fn step(line: &str) -> Option<Step> {
    let (word, rest) = line.split_once(' ')?;
    let (name, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let (from, rest) = match rest.strip_prefix('[') {
        Some(rest) => {
            let (version, rest) = rest.split_once(']')?;
            (Some(version.to_string()), rest.trim_start())
        }
        None => (None, rest),
    };
    let name = name.to_string();
    match word {
        "Remv" | "Purg" => Some(Step::Remove(PlannedPackage {
            name,
            from,
            to: None,
            security: None,
        })),
        "Inst" => {
            let (version, origins) = rest.strip_prefix('(')?.split_once(' ')?;
            let is_new = from.is_none();
            let package = PlannedPackage {
                name,
                from,
                to: Some(version.to_string()),
                security: Some(is_security(origins)),
            };
            Some(if is_new {
                Step::Install(package)
            } else {
                Step::Upgrade(package)
            })
        }
        _ => None,
    }
}

/// Образец для `apt-cache search`: он понимает запрос как регулярное
/// выражение, а пользователь ищет текст.
pub(super) fn search_pattern(text: &str) -> String {
    let mut pattern = String::with_capacity(text.len());
    for sign in text.chars() {
        if matches!(sign, '.' | '+') {
            pattern.push('\\');
        }
        pattern.push(sign);
    }
    pattern
}

/// Имя и описание из строки поиска `имя - описание`.
pub(super) fn found(line: &str) -> Option<(&str, &str)> {
    line.split_once(" - ")
}

/// Разбирает `apt-cache show`: поля с двоеточием, продолжения с пробела.
/// `None`, если такого пакета APT не знает.
pub(super) fn details(text: &str) -> Option<PackageDetails> {
    let mut fields: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut current = "";
    for line in text.lines() {
        if line.is_empty() {
            // Дальше тот же пакет из другого источника.
            break;
        }
        if let Some(more) = line.strip_prefix(' ') {
            fields.entry(current).or_default().push(more);
        } else if let Some((name, value)) = line.split_once(':') {
            current = name;
            fields.entry(name).or_default().push(value.trim());
        }
    }
    let one = |name: &str| fields.get(name).and_then(|lines| lines.first().copied());
    let summary = ["Description-en", "Description"]
        .iter()
        .find_map(|name| fields.get(name));
    let mut description = String::new();
    for (index, line) in summary.into_iter().flatten().enumerate() {
        // Точка — пустая строка между абзацами. Первая строка — краткое
        // описание, за ним начинается полное.
        let break_before = index == 1 || line.trim() == ".";
        if break_before {
            description.push_str("\n\n");
        }
        if line.trim() != "." {
            if !description.is_empty() && !description.ends_with('\n') {
                description.push('\n');
            }
            description.push_str(line);
        }
    }
    Some(PackageDetails {
        version: one("Version")?.to_string(),
        description,
        homepage: one("Homepage").map(str::to_string),
        installed_bytes: one("Installed-Size")
            .and_then(|size| size.parse::<u64>().ok())
            .map(|kilobytes| kilobytes * 1024),
        depends: one("Depends")
            .map(|list| list.split(", ").map(str::to_string).collect())
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Состояние читается по знакам dpkg; остатки настроек — не пакет.
    #[test]
    fn dpkg_signs_are_understood() {
        let line = |status: &str| format!("curl\tarm64\t7.88.1-10+deb12u5\t{status}\tget - a file");
        let read = |status: &str| installed(&line(status), "arm64");
        let plain = read("ii ").unwrap();
        assert_eq!(plain.name, "curl");
        assert_eq!(plain.description, "get - a file");
        assert!(!plain.held && !plain.unfinished);
        assert!(read("hi ").unwrap().held);
        for status in ["iF ", "iU ", "iH ", "it ", "iiR"] {
            assert!(read(status).unwrap().unfinished, "{status}");
        }
        for status in ["rc ", "un ", "pn "] {
            assert!(read(status).is_none(), "{status}");
        }
    }

    /// Архитектура входит в имя, только если она чужая.
    #[test]
    fn a_foreign_architecture_is_part_of_the_name() {
        let name = |architecture: &str| {
            installed(&format!("libc6\t{architecture}\t2\tii \tC"), "amd64")
                .unwrap()
                .name
        };
        assert_eq!(name("amd64"), "libc6");
        assert_eq!(name("all"), "libc6");
        assert_eq!(name("i386"), "libc6:i386");
    }

    /// Строки сняты в Ubuntu 22.04 и 25.10.
    #[test]
    fn upgrades_are_read() {
        let line = "libc6/jammy-updates,jammy-security 2.35-0ubuntu3.20 arm64 [upgradable from: 2.35-0ubuntu3.19]";
        assert_eq!(
            upgrade(line, "arm64"),
            Some(Upgrade {
                name: "libc6".to_string(),
                version: "2.35-0ubuntu3.20".to_string(),
                security: Some(true),
            })
        );
        let line = "dbus/stable 1:1.16.2-1 i386 [upgradable from: 1:1.16.1-1]";
        let read = upgrade(line, "amd64").unwrap();
        assert_eq!(
            (read.name.as_str(), read.security),
            ("dbus:i386", Some(false))
        );
        for odd in ["Listing...", "", "curl 1 [upgradable from: 0]", "a/b c"] {
            assert_eq!(upgrade(odd, "arm64"), None, "{odd}");
        }
    }

    /// Слова `apt` отличаются от непонятных строк.
    #[test]
    fn remarks_are_told_from_unknown_lines() {
        assert_eq!(remark("Listing..."), Some(None));
        assert_eq!(
            remark(
                "WARNING: apt does not have a stable CLI interface. Use with caution in scripts."
            ),
            Some(None)
        );
        assert_eq!(remark("W: no key"), Some(Some("W: no key")));
        assert_eq!(remark("curl 1 2 3"), None);
    }

    /// Строки плана сняты в Debian 12, 13 и Ubuntu 22.04.
    #[test]
    fn plan_lines_are_read() {
        let package = |name: &str, from: Option<&str>, to: Option<&str>, security| PlannedPackage {
            name: name.to_string(),
            from: from.map(str::to_string),
            to: to.map(str::to_string),
            security,
        };
        for (line, wanted) in [
            (
                "Inst dpkg [1.21.1ubuntu2.6] (1.21.1ubuntu2.7 Ubuntu:22.04/jammy-updates, Ubuntu:22.04/jammy-security [arm64])",
                Step::Upgrade(package("dpkg", Some("1.21.1ubuntu2.6"), Some("1.21.1ubuntu2.7"), Some(true))),
            ),
            (
                "Inst libkrb5support0 (1.21.3-5+deb13u2 Debian-Security:13/stable-security [arm64])",
                Step::Install(package("libkrb5support0", None, Some("1.21.3-5+deb13u2"), Some(true))),
            ),
            (
                "Inst libmnl0 (1.0.5-3 Debian:13.8/stable [arm64]) []",
                Step::Install(package("libmnl0", None, Some("1.0.5-3"), Some(false))),
            ),
            (
                "Remv login [1:4.16.0-2+really2.41.5-0+deb13u1]",
                Step::Remove(package("login", Some("1:4.16.0-2+really2.41.5-0+deb13u1"), None, None)),
            ),
            (
                "Remv pt-app [1.0] [pt-x ]",
                Step::Remove(package("pt-app", Some("1.0"), None, None)),
            ),
        ] {
            assert_eq!(step(line), Some(wanted), "{line}");
        }
        for odd in [
            "Inst",
            "Inst a",
            "Inst a [1",
            "Inst a [1] 2",
            "Conf a (1 x)",
        ] {
            assert_eq!(step(odd), None, "{odd}");
        }
    }

    /// Знаки имени не становятся знаками выражения.
    #[test]
    fn the_search_text_is_literal() {
        assert_eq!(search_pattern("g++"), "g\\+\\+");
        assert_eq!(search_pattern("python3.1"), "python3\\.1");
        assert_eq!(search_pattern("-doc"), "-doc");
        assert_eq!(
            found("gcc - the - compiler"),
            Some(("gcc", "the - compiler"))
        );
    }

    /// Описание собирается по абзацам, второй источник не читается.
    #[test]
    fn details_are_read() {
        let text = "Package: nginx\nVersion: 1.26.3-3\nInstalled-Size: 1604\nDepends: libc6 (>= 2.34), iproute2\nHomepage: https://nginx.org\nDescription-en: small server\n Nginx is\n a server.\n .\n  * fast\nDescription-md5: 1\n\nPackage: nginx\nVersion: 1\n";
        let read = details(text).unwrap();
        assert_eq!(read.version, "1.26.3-3");
        assert_eq!(
            read.description,
            "small server\n\nNginx is\na server.\n\n * fast"
        );
        assert_eq!(read.homepage.as_deref(), Some("https://nginx.org"));
        assert_eq!(read.installed_bytes, Some(1604 * 1024));
        assert_eq!(read.depends, ["libc6 (>= 2.34)", "iproute2"]);
        assert_eq!(details(""), None);
    }
}
