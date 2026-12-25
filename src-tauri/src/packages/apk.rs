//! Слова apk (Alpine): установленные пакеты, список обновлений, строки плана и
//! описание. Только разбор текста: команды стоят в `scripts/package_*.sh`.

use super::plan::Step;
use super::read::{Installed, Upgrade};
use crate::models::{PackageDetails, PlannedPackage};

/// Разбирает строку базы установленных: имя, архитектура, версия, знаки
/// поломки, описание. `held` приходит отдельно.
pub(super) fn installed(line: &str) -> Option<Installed> {
    let fields: Vec<&str> = line.splitn(5, '\t').collect();
    let &[name, architecture, version, broken, description] = fields.as_slice() else {
        return None;
    };
    Some(Installed {
        name: name.to_string(),
        architecture: architecture.to_string(),
        version: version.to_string(),
        description: description.to_string(),
        held: false,
        unfinished: !broken.is_empty(),
    })
}

/// Делит `имя-версия-rN` на имя и версию: версия — два последних куска.
fn split_version(package: &str) -> Option<(&str, &str)> {
    let release = package.rfind('-')?;
    let version = package[..release].rfind('-')?;
    let (name, rest) = (&package[..version], &package[version + 1..]);
    (!name.is_empty() && rest.starts_with(|sign: char| sign.is_ascii_digit()))
        .then_some((name, rest))
}

/// Разбирает строку `apk list --upgradable`:
/// `имя-версия архитектура {исходник} (лицензия) [upgradable from: имя-версия]`.
pub(super) fn upgrade(line: &str) -> Option<Upgrade> {
    line.contains(" [upgradable from: ").then_some(())?;
    let (name, version) = split_version(line.split(' ').next()?)?;
    Some(Upgrade {
        name: name.to_string(),
        version: version.to_string(),
        security: None,
    })
}

/// Слова apk, которые к списку обновлений не относятся; предупреждение о
/// репозитории возвращается, чтобы его показать.
pub(super) fn remark(line: &str) -> Option<Option<&str>> {
    if line.trim().is_empty() {
        return Some(None);
    }
    line.starts_with("WARNING: ").then_some(Some(line))
}

/// Разбирает строку плана: `Installing имя (версия)`,
/// `Upgrading имя (версия -> версия)`, `Purging имя (версия)`. `None` —
/// незнакомое действие: такой план показывать нельзя.
pub(super) fn step(line: &str) -> Option<Step> {
    let (word, rest) = line.split_once(' ')?;
    let (name, versions) = rest.split_once(" (")?;
    // У пакета из помеченного репозитория метка стоит после имени.
    let name = name.split('@').next()?.to_string();
    let versions = versions.strip_suffix(')')?;
    let (from, to) = match versions.split_once(" -> ") {
        Some((from, to)) => (from, to),
        None => (versions, versions),
    };
    let package = |from: Option<&str>, to: Option<&str>| PlannedPackage {
        name,
        from: from.map(str::to_string),
        to: to.map(str::to_string),
        security: None,
    };
    match word {
        "Installing" => Some(Step::Install(package(None, Some(to)))),
        "Upgrading" | "Downgrading" | "Replacing" | "Reinstalling" => {
            Some(Step::Upgrade(package(Some(from), Some(to))))
        }
        "Purging" => Some(Step::Remove(package(Some(from), None))),
        _ => None,
    }
}

/// Кому нужен пакет, который `apk del` не удалил. Менеджер печатает это после
/// `имя: `, иногда на нескольких строках с отступом.
pub(super) fn needed_by(answer: &[&str], name: &str) -> Vec<String> {
    let start = format!("  {name}: ");
    let mut lines = answer
        .iter()
        .skip_while(|line| !line.starts_with(&start))
        .copied();
    let Some(first) = lines.next() else {
        return Vec::new();
    };
    std::iter::once(&first[start.len()..])
        // Продолжение отступает глубже, чем имя следующего пакета.
        .chain(lines.take_while(|line| line.starts_with("    ")))
        .flat_map(str::split_whitespace)
        .map(str::to_string)
        .collect()
}

/// Имя и описание из строки поиска `имя-версия-rN - описание`.
pub(super) fn found(line: &str) -> Option<(&str, &str)> {
    let (package, description) = line.split_once(" - ")?;
    Some((split_version(package)?.0, description))
}

/// Размер вида `1262 KiB` или `1.5 MiB` в байтах.
fn bytes(size: &str) -> Option<u64> {
    let (number, unit) = size.trim().split_once(' ')?;
    let factor = match unit {
        "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    // Число неотрицательно, а размеры пакетов далеки от границ u64.
    let number = number.parse::<f64>().ok().filter(|number| *number >= 0.0)?;
    Some((number * factor) as u64)
}

/// Разбирает `apk info -a`: части с заголовком `имя-версия слово:` и пустой
/// строкой после каждой. Если версий две, берётся первая. `None`, если apk
/// такого пакета не знает.
pub(super) fn details(text: &str, name: &str) -> Option<PackageDetails> {
    let mut read = PackageDetails::default();
    let mut current = None;
    for line in text.lines() {
        let heading = line.strip_suffix(':').and_then(|line| {
            let (package, what) = line.split_once(' ')?;
            let (of, version) = split_version(package)?;
            (of == name).then_some((version, what))
        });
        if let Some((version, what)) = heading {
            if read.version.is_empty() {
                read.version = version.to_string();
            }
            current = (read.version == version).then_some(what);
            continue;
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match current {
            Some("description") => read.description = line.to_string(),
            Some("webpage") => read.homepage = Some(line.to_string()),
            Some("installed size") => read.installed_bytes = bytes(line),
            Some("depends on") => read.depends.push(line.to_string()),
            _ => {}
        }
    }
    (!read.version.is_empty()).then_some(read)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Строки сняты в Alpine 3.20 и 3.25.
    #[test]
    fn upgrades_are_read() {
        let line = "busybox-binsh-1.38.0-r13 aarch64 {busybox} (GPL-2.0-only) [upgradable from: busybox-binsh-1.38.0-r9]";
        let read = upgrade(line).unwrap();
        assert_eq!(
            (read.name.as_str(), read.version.as_str(), read.security),
            ("busybox-binsh", "1.38.0-r13", None)
        );
        for odd in [
            "",
            "musl-1.2.5-r4 aarch64 {musl} (MIT) [installed]",
            "x [upgradable from: y]",
        ] {
            assert_eq!(upgrade(odd), None, "{odd}");
        }
        assert_eq!(
            remark("WARNING: opening x: No such file"),
            Some(Some("WARNING: opening x: No such file"))
        );
        assert_eq!(remark("ERROR: x"), None);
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

    /// План читается целиком, а незнакомое действие — нет.
    #[test]
    fn plan_lines_are_read() {
        let names = |line: &str| match step(line) {
            Some(Step::Install(p)) => format!("+{} {:?} {:?}", p.name, p.from, p.to),
            Some(Step::Upgrade(p)) => format!("^{} {:?} {:?}", p.name, p.from, p.to),
            Some(Step::Remove(p)) => format!("-{} {:?} {:?}", p.name, p.from, p.to),
            None => "none".to_string(),
        };
        assert_eq!(
            names("Installing jq (1.8.2-r0)"),
            "+jq None Some(\"1.8.2-r0\")"
        );
        assert_eq!(
            names("Installing nginx@edge (1.30-r0)"),
            "+nginx None Some(\"1.30-r0\")"
        );
        assert_eq!(
            names("Upgrading musl (1-r3 -> 1-r4)"),
            "^musl Some(\"1-r3\") Some(\"1-r4\")"
        );
        assert_eq!(
            names("Purging curl (8.24.0-r0)"),
            "-curl Some(\"8.24.0-r0\") None"
        );
        assert_eq!(names("Teleporting curl (8.24.0-r0)"), "none");
        assert_eq!(names("Installing jq"), "none");
    }

    /// Кому нужен пакет, видно и на нескольких строках.
    #[test]
    fn who_needs_the_package_is_read() {
        let answer = [
            "World updated, but the following packages are not removed due to:",
            "  musl: apk-tools nginx busybox alpine-baselayout",
            "        curl musl-utils",
            "",
            "OK: 15.5 MiB in 27 packages",
        ];
        assert_eq!(
            needed_by(&answer, "musl"),
            [
                "apk-tools",
                "nginx",
                "busybox",
                "alpine-baselayout",
                "curl",
                "musl-utils"
            ]
        );
        assert!(needed_by(&answer, "curl").is_empty());
    }

    /// Поиск и сведения.
    #[test]
    fn found_packages_and_details_are_read() {
        assert_eq!(
            found("nginx-mod-dev-1.30.9-r0 - NGINX - files"),
            Some(("nginx-mod-dev", "NGINX - files"))
        );
        let text = "nginx-1.30.9-r0 description:\nHTTP server\n\nnginx-1.30.9-r0 webpage:\nhttps://www.nginx.org/\n\nnginx-1.30.9-r0 installed size:\n1262 KiB\n\nnginx-1.30.9-r0 depends on:\n/bin/sh\nso:libc.musl-aarch64.so.1\n\nnginx-1.28.0-r1 description:\nOld\n";
        let read = details(text, "nginx").unwrap();
        assert_eq!(read.version, "1.30.9-r0");
        assert_eq!(read.description, "HTTP server");
        assert_eq!(read.homepage.as_deref(), Some("https://www.nginx.org/"));
        assert_eq!(read.installed_bytes, Some(1262 * 1024));
        assert_eq!(read.depends, ["/bin/sh", "so:libc.musl-aarch64.so.1"]);
        assert_eq!(details("", "nginx"), None);
        assert_eq!(bytes("1.5 MiB"), Some(1_572_864));
        assert_eq!(bytes("many"), None);
    }

    /// Знак поломки в базе значит ненастроенный пакет.
    #[test]
    fn a_broken_mark_is_seen() {
        assert!(
            installed("pt-bad\taarch64\t1.0-r0\ts\tTest")
                .unwrap()
                .unfinished
        );
        assert!(
            !installed("pt-ok\taarch64\t1.0-r0\t\tTest")
                .unwrap()
                .unfinished
        );
        assert_eq!(installed("pt-ok\taarch64"), None);
    }
}
