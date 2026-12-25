//! Чтение без root: состояние пакетов, поиск в репозиториях и сведения о
//! пакете.

use super::{apk, apt, check_name};
use crate::models::{
    FoundPackage, Package, PackageDetails, PackageManager, PackageSearch, PackageState,
    PackageUpgrade, PackageWork,
};
use crate::package_failure::{PackageFailure, PackageReason};
use crate::script_output::{new_mark, sections};
use crate::ssh::{sanitize_remote_message, SshClient};
use std::collections::{HashMap, HashSet};

/// Общая часть скриптов; стоит перед каждым из них.
const COMMON: &str = include_str!("../scripts/package_common.sh");
/// Скрипты раздела; те же файлы проверяют сценарии в `scripts/packages/`.
const STATE_SCRIPT: &str = include_str!("../scripts/package_state.sh");
const SEARCH_SCRIPT: &str = include_str!("../scripts/package_search.sh");
const DETAILS_SCRIPT: &str = include_str!("../scripts/package_details.sh");
/// Предел вывода: слово «lib» находит в Debian десятки тысяч пакетов.
const OUTPUT_LIMIT: usize = 12 * 1024 * 1024;
/// Сколько найденных пакетов отдаётся интерфейсу.
const SHOWN: usize = 200;
/// Короче этого запрос находит слишком многое.
const SHORTEST_QUERY: usize = 2;

/// Скрипт вместе с общей частью.
pub(super) fn script(body: &str) -> String {
    format!("{COMMON}\n{body}")
}

/// Строка об установленном пакете до того, как к ней приписано обновление.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Installed {
    pub name: String,
    pub architecture: String,
    pub version: String,
    pub description: String,
    pub held: bool,
    /// Установлен не до конца: не настроен или повреждён.
    pub unfinished: bool,
}

/// Строка об обновлении.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Upgrade {
    pub name: String,
    pub version: String,
    pub security: Option<bool>,
}

/// Менеджер по слову скрипта. Чужой и отсутствующий — отказ `Unsupported`.
pub(super) fn manager_of(word: &str) -> Result<PackageManager, String> {
    match word {
        "apt" => Ok(PackageManager::Apt),
        "apk" => Ok(PackageManager::Apk),
        other => {
            let names = Some(other.to_string()).filter(|name| !name.is_empty());
            Err(
                PackageFailure::about(PackageReason::Unsupported, names.into_iter().collect(), "")
                    .into_error(),
            )
        }
    }
}

/// Кто работает с пакетами, по строке части `work`.
fn work_of(line: Option<&&str>) -> PackageWork {
    match line {
        Some(&"idle") => PackageWork::Idle,
        Some(line) if line.starts_with("busy") => PackageWork::Busy {
            program: Some(line["busy".len()..].trim().to_string())
                .filter(|program| !program.is_empty()),
        },
        _ => PackageWork::Unknown,
    }
}

/// Разбирает список обновлений. Рядом — предупреждения о репозиториях; ошибка —
/// строка, которую приложение не поняло: лучше признаться, что обновления
/// неизвестны, чем потерять одно из них.
fn upgrades_of(
    lines: &[&str],
    manager: PackageManager,
    native: &str,
) -> Result<(HashMap<String, PackageUpgrade>, Vec<String>), String> {
    let mut upgrades = HashMap::new();
    let mut remarks = Vec::new();
    for line in lines {
        let (upgrade, remark) = match manager {
            PackageManager::Apt => (apt::upgrade(line, native), apt::remark(line)),
            PackageManager::Apk => (apk::upgrade(line), apk::remark(line)),
        };
        match (upgrade, remark) {
            (Some(upgrade), _) => {
                upgrades.insert(
                    upgrade.name,
                    PackageUpgrade {
                        version: upgrade.version,
                        security: upgrade.security,
                    },
                );
            }
            (None, Some(remark)) => remarks.extend(remark.map(str::to_string)),
            (None, None) => return Err((*line).to_string()),
        }
    }
    Ok((upgrades, remarks))
}

/// Собирает состояние из ответа скрипта.
fn parse_state(output: &str, mark: &str) -> Result<PackageState, String> {
    let parts = sections(output, mark);
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let first = |name: &str| lines(name).first().copied().unwrap_or_default();
    let manager = manager_of(first("manager"))?;
    let native = first("native");
    let pinned: HashSet<&str> = lines("held").iter().copied().collect();
    let work = work_of(lines("work").first());

    let (mut upgrades, detail, read) = match parts.get("failed") {
        Some(answer) => (HashMap::new(), answer.join("\n"), false),
        None => match upgrades_of(lines("upgrades"), manager, native) {
            Ok((upgrades, remarks)) => (upgrades, remarks.join("\n"), true),
            Err(line) => (HashMap::new(), line, false),
        },
    };
    let lists_updated_at = first("lists").parse().ok();
    let mut unfinished = Vec::new();
    let mut packages = Vec::new();
    for line in lines("installed") {
        let installed = match manager {
            PackageManager::Apt => apt::installed(line, native),
            PackageManager::Apk => apk::installed(line),
        };
        let Some(installed) = installed else {
            continue;
        };
        if installed.unfinished {
            unfinished.push(installed.name.clone());
        }
        packages.push(Package {
            upgrade: upgrades.remove(&installed.name),
            held: installed.held || pinned.contains(installed.name.as_str()),
            name: installed.name,
            version: installed.version,
            architecture: installed.architecture,
            description: installed.description,
        });
    }
    // Пакет, который настраивают прямо сейчас, выглядит так же, как сломанный.
    // Если не видно, идёт ли работа, следы остаются: молчать о сломанном хуже,
    // а экран говорит, что занятость неизвестна.
    let busy = matches!(work, PackageWork::Busy { .. });
    if busy {
        unfinished.clear();
    }
    Ok(PackageState {
        manager,
        packages,
        upgrades_known: read && lists_updated_at.is_some(),
        detail: sanitize_remote_message(detail.trim()),
        lists_updated_at,
        work,
        unfinished,
        interrupted: !busy && parts.contains_key("interrupted"),
        reboot_required: parts.contains_key("reboot"),
    })
}

/// Читает состояние пакетов.
pub(super) fn state(client: &mut SshClient) -> Result<PackageState, String> {
    let mark = new_mark();
    let output = client.exec_posix_script_bounded(&script(STATE_SCRIPT), &[&mark], OUTPUT_LIMIT)?;
    parse_state(&output, &mark)
}

/// Узнаёт менеджер по возможностям сервера, не читая пакеты.
fn manager(client: &mut SshClient) -> Result<PackageManager, String> {
    let known = crate::ssh::detect_capabilities(client)?.package_manager;
    manager_of(match known.as_deref().unwrap_or_default() {
        "apt-get" => "apt",
        other => other,
    })
}

/// Слова запроса строчными буквами. `None`, если такого имени быть не может
/// или запрос слишком короткий: сервер спрашивать не о чем.
fn words_of(query: &str) -> Option<Vec<String>> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    let fits = |word: &String| {
        word.chars()
            .all(|sign| sign.is_ascii_alphanumeric() || matches!(sign, '+' | '-' | '.' | '_'))
    };
    let longest = words.iter().map(String::len).max()?;
    (longest >= SHORTEST_QUERY && words.iter().all(fits)).then_some(words)
}

/// Оставляет пакеты, в имени которых есть все слова: точное совпадение
/// первым, затем имена, которые с запроса начинаются.
fn pick<'a>(found: impl Iterator<Item = (&'a str, &'a str)>, words: &[String]) -> PackageSearch {
    let query = words.join(" ");
    let mut seen = HashSet::new();
    let mut packages: Vec<(u8, FoundPackage)> = found
        .filter_map(|(name, description)| {
            let lower = name.to_ascii_lowercase();
            let fits = words.iter().all(|word| lower.contains(word.as_str()));
            (fits && seen.insert(name)).then(|| {
                let rank = if lower == query {
                    0
                } else if lower.starts_with(&query) {
                    1
                } else {
                    2
                };
                let package = FoundPackage {
                    name: name.to_string(),
                    description: description.to_string(),
                };
                (rank, package)
            })
        })
        .collect();
    packages.sort_by(|(a, one), (b, other)| (a, &one.name).cmp(&(b, &other.name)));
    let more = packages.len() > SHOWN;
    packages.truncate(SHOWN);
    PackageSearch {
        packages: packages.into_iter().map(|(_, package)| package).collect(),
        more,
    }
}

/// Ищет пакеты в репозиториях по имени.
pub(super) fn search(client: &mut SshClient, query: &str) -> Result<PackageSearch, String> {
    let manager = manager(client)?;
    let Some(words) = words_of(query) else {
        return Ok(PackageSearch {
            packages: Vec::new(),
            more: false,
        });
    };
    // Менеджер ищет одно слово, и самое длинное находит меньше лишнего.
    let longest = words
        .iter()
        .max_by_key(|word| word.len())
        .cloned()
        .unwrap_or_default();
    let pattern = match manager {
        PackageManager::Apt => apt::search_pattern(&longest),
        PackageManager::Apk => longest,
    };
    let output =
        client.exec_posix_script_bounded(&script(SEARCH_SCRIPT), &[&pattern], OUTPUT_LIMIT)?;
    let found = output.lines().filter_map(|line| match manager {
        PackageManager::Apt => apt::found(line),
        PackageManager::Apk => apk::found(line),
    });
    Ok(pick(found, &words))
}

/// Читает сведения о пакете.
pub(super) fn details(client: &mut SshClient, name: &str) -> Result<PackageDetails, String> {
    check_name(name)?;
    let manager = manager(client)?;
    let output =
        client.exec_posix_script_bounded(&script(DETAILS_SCRIPT), &[name], OUTPUT_LIMIT)?;
    match manager {
        PackageManager::Apt => apt::details(&output),
        PackageManager::Apk => apk::details(&output, name),
    }
    .ok_or_else(|| PackageFailure::of(PackageReason::NotFound, name).into_error())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ скрипта на Debian: чужая архитектура, удержанный пакет, остатки
    /// настроек и сломанный пакет.
    const DEBIAN: &str = "M manager\napt\nM native\namd64\nM installed\nlibc6\tamd64\t2.36-9\tii \tGNU C Library\nlibc6\ti386\t2.36-9\tii \tGNU C Library\nnginx\tamd64\t1.22\thi \tserver\nold\tall\t1\trc \tgone\npt-bad\tall\t1.0\tiF \tbad\nM upgrades\nListing...\nlibc6/stable-security 2.36-10 amd64 [upgradable from: 2.36-9]\nW: no key\nM lists\n1798195328\nM interrupted\nM work\nidle\nM reboot\n";

    /// Обновление достаётся своему пакету, а не соседу с тем же именем.
    #[test]
    fn the_state_of_debian_is_read() {
        let state = parse_state(DEBIAN, "M").unwrap();
        assert_eq!(state.manager, PackageManager::Apt);
        let names: Vec<_> = state.packages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["libc6", "libc6:i386", "nginx", "pt-bad"]);
        assert_eq!(
            state.packages[0].upgrade,
            Some(PackageUpgrade {
                version: "2.36-10".to_string(),
                security: Some(true)
            })
        );
        assert_eq!(state.packages[1].upgrade, None);
        assert!(state.packages[2].held);
        assert_eq!(state.unfinished, ["pt-bad"]);
        assert!(state.interrupted && state.reboot_required && state.upgrades_known);
        assert_eq!(state.detail, "W: no key");
        assert_eq!(state.lists_updated_at, Some(1_798_195_328));
    }

    /// Пока идёт установка, ничего не названо сломанным.
    #[test]
    fn nothing_is_broken_while_someone_works() {
        for (word, work) in [
            (
                "busy apt-get",
                PackageWork::Busy {
                    program: Some("apt-get".to_string()),
                },
            ),
            ("busy ", PackageWork::Busy { program: None }),
        ] {
            let state = parse_state(&DEBIAN.replace("idle", word), "M").unwrap();
            assert_eq!(state.work, work);
            assert!(state.unfinished.is_empty() && !state.interrupted);
        }
        // Не видно, работает ли кто-то: молчать о сломанном нельзя.
        let state = parse_state(&DEBIAN.replace("idle", "unknown"), "M").unwrap();
        assert_eq!(state.work, PackageWork::Unknown);
        assert_eq!(state.unfinished, ["pt-bad"]);
        assert!(state.interrupted);
    }

    /// Непрочитанные обновления не выдаются за их отсутствие.
    #[test]
    fn unread_upgrades_are_not_an_empty_list() {
        let failed = DEBIAN.replace("M upgrades\nListing...", "M failed\nE: Malformed entry 1");
        let state = parse_state(&failed, "M").unwrap();
        assert!(!state.upgrades_known && state.detail.starts_with("E: Malformed"));
        let odd = DEBIAN.replace("W: no key", "something new");
        let state = parse_state(&odd, "M").unwrap();
        assert!(!state.upgrades_known);
        assert_eq!(state.detail, "something new");
        let missing = DEBIAN.replace("1798195328", "missing");
        let state = parse_state(&missing, "M").unwrap();
        assert!(!state.upgrades_known && state.lists_updated_at.is_none());
    }

    /// Alpine: закреплённая версия и знак поломки.
    #[test]
    fn the_state_of_alpine_is_read() {
        let output = "M manager\napk\nM installed\npt-app\taarch64\t1.0-r0\t\tapp\npt-bad\taarch64\t1.0-r0\ts\tbad\nM upgrades\npt-app-2.0-r0 aarch64 {pt-app} (MIT) [upgradable from: pt-app-1.0-r0]\nM held\npt-app\nM lists\n1\nM work\nidle\n";
        let state = parse_state(output, "M").unwrap();
        assert!(state.packages[0].held);
        assert_eq!(
            state.packages[0].upgrade.as_ref().unwrap().version,
            "2.0-r0"
        );
        assert_eq!(state.unfinished, ["pt-bad"]);
        assert!(!state.reboot_required);
    }

    /// Чужой менеджер назван, а не принят за сбой.
    #[test]
    fn another_manager_is_named() {
        let refused = |word: &str| {
            let error = parse_state(&format!("M manager\n{word}\n"), "M").unwrap_err();
            PackageFailure::parse(&error).unwrap()
        };
        assert_eq!(refused("dnf").reason, PackageReason::Unsupported);
        assert_eq!(refused("dnf").names, ["dnf"]);
        assert!(refused("").names.is_empty());
    }

    /// Запрос понимается буквально; невозможное имя сервер не ищет.
    #[test]
    fn the_query_is_checked() {
        assert_eq!(
            words_of(" G++  Doc "),
            Some(vec!["g++".into(), "doc".into()])
        );
        assert_eq!(words_of("-doc"), Some(vec!["-doc".into()]));
        for odd in ["", " ", "a", "pt-[", "a;b", "пакет", "x*"] {
            assert_eq!(words_of(odd), None, "{odd}");
        }
    }

    /// Точное имя первым, повторы убраны, лишнее отброшено.
    #[test]
    fn the_best_match_comes_first() {
        let found = [
            ("python3-nginx", "a"),
            ("nginx-core", "b"),
            ("nginx", "c"),
            ("nginx", "c again"),
            ("apache2", "d"),
        ];
        let result = pick(found.into_iter(), &["nginx".to_string()]);
        let names: Vec<_> = result.packages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["nginx", "nginx-core", "python3-nginx"]);
        assert!(!result.more);
        let names: Vec<String> = (0..201).map(|n| format!("lib{n}")).collect();
        let many = names.iter().map(|name| (name.as_str(), ""));
        let result = pick(many, &["lib".to_string()]);
        assert_eq!((result.packages.len(), result.more), (200, true));
    }
}
