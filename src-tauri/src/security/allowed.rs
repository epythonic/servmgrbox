//! Разрешено ли `unattended-upgrades` брать исправления из источников безопасности.
//!
//! Включённая программа без разрешённых источников каждый день отрабатывает без
//! ошибок и не ставит ничего. Правила сверки повторяют её собственные
//! (`match_whitelist_string`); их проверяли на программе из Debian 12, 13 и
//! Ubuntu 22.04, 24.04. Чего приложение не понимает, то помехой не называется.

use crate::wildcard;
use std::collections::HashMap;

/// Что программа пропустит, хотя и работает.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Limits {
    /// В настройках APT нет ни одного источника исправлений.
    pub no_source: bool,
    /// Ни один из источников исправлений программе не разрешён.
    pub all_excluded: bool,
    /// Выпуски источников исправлений, из которых она не берёт.
    pub sources: Vec<String>,
    /// Имена пакетов, которые она не обновляет: выражения, как в настройках.
    pub skipped: Vec<String>,
    /// Имена пакетов, кроме которых она не обновляет ничего; пусто — любые.
    pub only: Vec<String>,
}

/// Источник исправлений из строки `fix_targets`.
struct Source<'a> {
    release: &'a str,
    origin: &'a str,
    suite: &'a str,
    codename: &'a str,
    label: &'a str,
    component: &'a str,
    /// Имя сервера без протокола, порта и пути: так его знает программа.
    site: &'a str,
}

impl<'a> Source<'a> {
    /// Разбирает строку; `None` — она не о загруженном источнике: пока списков
    /// нет, сверять не с чем.
    fn of(line: &'a str) -> Option<Self> {
        let fields: Vec<&str> = line.splitn(9, '|').collect();
        let &[_, _, release, origin, suite, codename, label, component, address] =
            fields.as_slice()
        else {
            return None;
        };
        if [origin, suite, codename, label]
            .iter()
            .all(|word| word.is_empty())
        {
            return None;
        }
        let host = address.split_once("://").map_or("", |(_, rest)| rest);
        let host = host.split('/').next().unwrap_or_default();
        let host = host.rsplit('@').next().unwrap_or_default();
        Some(Self {
            release,
            origin,
            suite,
            codename,
            label,
            component,
            site: host.split(':').next().unwrap_or_default(),
        })
    }

    /// Подходит ли источник под одно правило вида `origin=Debian,label=…`.
    fn fits(&self, rule: &Rule) -> bool {
        !rule.is_empty()
            && rule.iter().all(|(what, wanted)| {
                let actual = match what.as_str() {
                    "o" | "origin" => self.origin,
                    "l" | "label" => self.label,
                    "a" | "suite" | "archive" => self.suite,
                    "n" | "codename" => self.codename,
                    "c" | "component" => self.component,
                    "site" => self.site,
                    // Незнакомое слово или неподставленное имя системы.
                    _ => return true,
                };
                wanted.contains(['$', '['])
                    || wildcard::matches(wanted.as_bytes(), actual.as_bytes())
            })
    }

    /// Разрешён ли источник хотя бы одним правилом. Ubuntu кладёт исправления и в
    /// выпуск `-updates`: разрешённого `-updates` достаточно.
    fn is_allowed(&self, rules: &[Rule]) -> bool {
        let updates = self.suite.replace("-security", "-updates");
        let copied = Source {
            suite: &updates,
            ..*self
        };
        rules
            .iter()
            .any(|rule| self.fits(rule) || (self.origin == "Ubuntu" && copied.fits(rule)))
    }
}

/// Условия правила: что сравнить и с чем.
type Rule = Vec<(String, String)>;

/// Знак, который заменяет запятую внутри значения, пока правило делится по запятым.
const COMMA: &str = "\u{1}";

/// Разбирает правило `Origins-Pattern`.
fn pattern(text: &str) -> Rule {
    let text = text.replace("\\,", COMMA);
    text.split(',')
        .filter(|part| !part.trim().is_empty())
        .map(|part| {
            let (what, value) = part.split_once('=').unwrap_or((part, ""));
            (what.trim().to_string(), value.trim().replace(COMMA, ","))
        })
        .collect()
}

/// Разбирает старое правило `Allowed-Origins`: `Ubuntu:noble-security` или через
/// пробел.
fn pair(text: &str) -> Rule {
    let text = text.replace("\\:", COMMA);
    let halves = text
        .split_once(':')
        .or_else(|| text.trim().split_once(char::is_whitespace));
    let Some((origin, suite)) = halves else {
        return Vec::new();
    };
    [("o", origin), ("a", suite)]
        .map(|(what, value)| {
            let value = value.trim().replace(COMMA, ":").replace("\\,", ",");
            (what.to_string(), value)
        })
        .to_vec()
}

/// Складывает части `auto-rules`, `auto-distro` и `auto-sources`.
pub(super) fn read(parts: &HashMap<&str, Vec<&str>>) -> Limits {
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    // Программы нет или ответ оборван: говорить не о чем.
    if !parts.contains_key("auto-sources") {
        return Limits::default();
    }
    let distro = lines("auto-distro");
    let known = |text: &str| {
        let mut text = text.to_string();
        for (at, name) in ["distro_id", "distro_codename"].into_iter().enumerate() {
            if let Some(value) = distro.get(at).filter(|value| !value.is_empty()) {
                text = text.replace(&format!("${{{name}}}"), value);
                text = text.replace(&format!("${name}"), value);
            }
        }
        text
    };
    let mut rules: Vec<Rule> = Vec::new();
    let mut limits = Limits::default();
    for line in lines("auto-rules") {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.to_ascii_lowercase();
        let Some((list, _)) = name
            .strip_prefix("unattended-upgrade::")
            .and_then(|name| name.split_once("::"))
        else {
            continue;
        };
        match list {
            "allowed-origins" => rules.push(pair(&known(value))),
            "origins-pattern" => rules.push(pattern(&known(value))),
            "package-blacklist" if !value.is_empty() => limits.skipped.push(value.to_string()),
            "package-whitelist" if !value.is_empty() => limits.only.push(value.to_string()),
            _ => {}
        }
    }
    let targets = lines("auto-sources");
    limits.no_source = targets.is_empty();
    let sources: Vec<Source> = targets.iter().filter_map(|line| Source::of(line)).collect();
    let (allowed, excluded): (Vec<&Source>, Vec<&Source>) =
        sources.iter().partition(|source| source.is_allowed(&rules));
    limits.all_excluded = allowed.is_empty() && !excluded.is_empty();
    limits.sources = excluded
        .iter()
        .map(|source| source.release.to_string())
        .collect();
    limits.sources.sort();
    limits.sources.dedup();
    limits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script_output::sections;

    /// Правила и источники Debian 12, как их печатает сервер.
    const DEBIAN: &str = "M auto-rules\nUnattended-Upgrade::Origins-Pattern::=origin=Debian,codename=${distro_codename},label=Debian\nUnattended-Upgrade::Origins-Pattern::=origin=Debian,codename=${distro_codename}-security,label=Debian-Security\nM auto-distro\nDebian\nbookworm\nM auto-sources\n/f|k|bookworm-security|Debian|oldstable-security|bookworm-security|Debian-Security|main|http://deb.debian.org/debian-security\n";
    /// То же для Ubuntu 24.04 с двумя разделами.
    const UBUNTU: &str = "M auto-rules\nUnattended-Upgrade::Allowed-Origins::=${distro_id}:${distro_codename}\nUnattended-Upgrade::Allowed-Origins::=${distro_id}:${distro_codename}-security\nM auto-distro\nUbuntu\nnoble\nM auto-sources\n/f|k|noble-security|Ubuntu|noble-security|noble|Ubuntu|main|http://ports.ubuntu.com/ubuntu-ports\n/f|k|noble-security|Ubuntu|noble-security|noble|Ubuntu|universe|http://ports.ubuntu.com/ubuntu-ports\n";

    /// Ограничения по ответу сервера.
    fn limits(output: &str) -> Limits {
        read(&sections(output, "M"))
    }

    /// Обычные настройки ничему не мешают.
    #[test]
    fn the_settings_of_the_distribution_allow_fixes() {
        assert_eq!(limits(DEBIAN), Limits::default());
        assert_eq!(limits(UBUNTU), Limits::default());
        // Без программы частей нет.
        assert_eq!(limits("M auto-settings\n"), Limits::default());
    }

    /// Без правила о безопасности ни одно исправление не ставится.
    #[test]
    fn an_excluded_source_is_told() {
        let excluded = |output: &str| {
            let read = limits(output);
            assert!(read.all_excluded, "{output}");
            read.sources
        };
        let line = "Unattended-Upgrade::Origins-Pattern::=origin=Debian,codename=${distro_codename}-security,label=Debian-Security\n";
        assert_eq!(excluded(&DEBIAN.replace(line, "")), ["bookworm-security"]);
        let line =
            "Unattended-Upgrade::Allowed-Origins::=${distro_id}:${distro_codename}-security\n";
        assert_eq!(excluded(&UBUNTU.replace(line, "")), ["noble-security"]);
        // Правила очищены следующим файлом; пустое правило не подходит ничему.
        let bare = "M auto-rules\nUnattended-Upgrade::Origins-Pattern::=\nM auto-distro\nDebian\nbookworm\nM auto-sources\n";
        let source = DEBIAN.split("M auto-sources\n").nth(1).unwrap();
        assert_eq!(excluded(&format!("{bare}{source}")), ["bookworm-security"]);
        // Источника нет вовсе.
        assert!(limits(bare).no_source);
        // Списки ещё не загружены: сверять не с чем.
        let unloaded = limits(&format!(
            "{bare}/f|k|bookworm-security|||||main|http://x/y\n"
        ));
        assert_eq!(unloaded, Limits::default());
    }

    /// Часть источников может быть не разрешена, а остальные — да.
    #[test]
    fn a_part_of_the_sources_may_be_left_out() {
        let more = format!("{UBUNTU}/f|k|noble-apps-security|UbuntuESMApps|noble-apps-security|noble|UbuntuESMApps|main|https://esm.ubuntu.com/apps/ubuntu\n");
        let read = limits(&more);
        assert!(!read.all_excluded);
        assert_eq!(read.sources, ["noble-apps-security"]);
    }

    /// Правило сверяется так же, как в самой программе.
    #[test]
    fn a_rule_is_read_as_the_program_reads_it() {
        let source = "/f|k|bookworm-security|Debian, Inc|oldstable-security|bookworm-security|Debian-Security|main|https://user@mirror.example.com:8080/debian-security";
        let source = Source::of(source).unwrap();
        for (rule, fits) in [
            ("origin=Debian\\, Inc", true),
            ("o = Debian* , n = bookworm-security", true),
            ("a=oldstable-?ecurity,c=main", true),
            ("site=mirror.example.com", true),
            ("site=*.debian.org", false),
            ("label=debian-security", false),
            ("origin=Debian*,label=Debian", false),
            ("", false),
            // Непонятное не выдаётся за запрет.
            ("codename=${other}-security", true),
            ("codename=[a-c]*", true),
        ] {
            assert_eq!(source.fits(&pattern(rule)), fits, "{rule}");
        }
        assert_eq!(pair("Ubuntu noble-security"), pair("Ubuntu:noble-security"));
        assert_eq!(pair("a\\:b:c")[0].1, "a:b");
    }

    /// Ubuntu кладёт исправления и в `-updates`, Debian — нет.
    #[test]
    fn updates_of_ubuntu_hold_the_fixes_too() {
        let updates = UBUNTU.replace("codename}-security\n", "codename}-updates\n");
        assert_eq!(limits(&updates), Limits::default());
        let debian = DEBIAN.replace(
            "origin=Debian,codename=${distro_codename}-security,label=Debian-Security",
            "origin=Debian,suite=oldstable-updates",
        );
        assert!(limits(&debian).all_excluded);
    }

    /// Списки имён показываются, как записаны.
    #[test]
    fn names_that_are_left_out_are_told() {
        let rules = "M auto-rules\nunattended-upgrade::package-blacklist::=linux-\nUnattended-Upgrade::Package-Blacklist::=\nUnattended-Upgrade::Package-Whitelist::=^curl$\n";
        let read = limits(&DEBIAN.replace("M auto-rules\n", rules));
        assert_eq!(
            (read.skipped, read.only),
            (vec!["linux-".to_string()], vec!["^curl$".to_string()])
        );
    }
}
