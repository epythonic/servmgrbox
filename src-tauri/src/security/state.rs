//! Состояние защиты: исправления, основания для ответа «их нет» и срок поддержки
//! выпуска.

use super::auto;
use crate::models::{
    PackageManager, ReleaseSupport, SecurityAnswer, SecurityState, SecurityUpdates, WaitingFix,
};
use crate::package_manager;
use crate::package_upgrades::{self, Upgrades};
use crate::reboot_need;
use crate::script_output::{new_mark, sections};
use crate::ssh::SshClient;
use chrono::{Datelike, NaiveDate};
use std::collections::HashMap;

/// Скрипт состояния; тот же файл проверяют сценарии в `scripts/packages/`.
const STATE_SCRIPT: &str = include_str!("../scripts/security_state.sh");
/// Предел вывода: по строке на обновление.
const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;

/// Скрипт вместе с общими частями.
fn script() -> String {
    [
        package_manager::COMMON_SCRIPT,
        package_upgrades::SCRIPT,
        auto::SCRIPT,
        reboot_need::SCRIPT,
        STATE_SCRIPT,
    ]
    .join("\n")
}

/// Читает состояние.
pub(super) fn read(client: &mut SshClient) -> Result<SecurityState, String> {
    let mark = new_mark();
    let output = client.exec_posix_script_bounded(&script(), &[&mark], OUTPUT_LIMIT)?;
    Ok(parse(&output, &mark))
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

/// День `ГГГГ-ММ-ДД`, если такой бывает: дни приходят из файлов сервера.
fn day(word: &str) -> Option<String> {
    let day = NaiveDate::parse_from_str(word.trim(), "%Y-%m-%d").ok()?;
    (0..=9999)
        .contains(&day.year())
        .then(|| day.format("%Y-%m-%d").to_string())
}

/// Срок поддержки, если его сообщает сам сервер. Колонка `eol-lts` есть только у
/// Debian; платная поддержка (`eol-esm`, `eol-elts`) не называется: включена ли
/// она, сервер не говорит.
fn support_of(parts: &HashMap<&str, Vec<&str>>) -> ReleaseSupport {
    let line = |part: &str, at: usize| {
        let lines = parts.get(part)?;
        lines.get(at).copied()
    };
    let column = |name: &str| -> Option<String> {
        let place = line("support", 0)?
            .split(',')
            .position(|title| title == name)?;
        day(line("support", 1)?.split(',').nth(place)?)
    };
    ReleaseSupport {
        release: line("release", 2).unwrap_or_default().trim().to_string(),
        ends: line("support-end", 0)
            .and_then(day)
            .or_else(|| column("eol")),
        extended_ends: column("eol-lts"),
    }
}

/// Собирает состояние из ответа скрипта.
fn parse(output: &str, mark: &str) -> SecurityState {
    let parts = sections(output, mark);
    let first = |name: &str| -> &str {
        parts
            .get(name)
            .and_then(|lines| lines.first())
            .map(|line| line.trim())
            .unwrap_or_default()
    };
    let word = first("manager");
    let manager = package_manager::supported(word);
    let updates = manager.map(|manager| {
        let found = package_upgrades::read(&parts, manager);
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
    });
    SecurityState {
        manager,
        manager_name: word.to_string(),
        updates,
        support: support_of(&parts),
        auto_updates: (manager == Some(PackageManager::Apt)).then(|| auto::judge(&parts)),
        reboot: reboot_need::judge(&parts),
        now: first("now").parse().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ скрипта на Ubuntu: исправление, перекрытое обычной версией,
    /// удержанное исправление и обычное обновление.
    const UBUNTU: &str = "M manager\napt\nM native\namd64\nM upgrades\nListing...\nadsys/noble-updates 3 amd64 [upgradable from: 1]\nlibc6/noble-security 2 amd64 [upgradable from: 1]\nvim/noble-updates 2 amd64 [upgradable from: 1]\nM fixes\nadsys\nlibc6\nM held\nlibc6\nM lists\n1798195328\nM sources\n1798000000\n1798190000\n?\nM now\n1798200000\nM release\nubuntu\nnoble\nUbuntu 24.04.5 LTS\nM support\nversion,codename,series,created,release,eol,eol-server,eol-esm\n24.04 LTS,Noble Numbat,noble,2023-10-12,2024-04-25,2029-05-31,2029-05-31,2034-04-25\nM auto-settings\nM auto-timer\ncron no\nM kernel-running\n6.8.0-31-generic\n";

    /// Исправления названы, остальные обновления посчитаны, источник взят самый
    /// новый.
    #[test]
    fn waiting_fixes_are_told_from_other_upgrades() {
        let state = parse(UBUNTU, "M");
        let updates = state.updates.unwrap();
        assert_eq!(updates.answer, SecurityAnswer::Known);
        let fixes: Vec<_> = updates
            .fixes
            .iter()
            .map(|fix| {
                (
                    fix.name.as_str(),
                    fix.from.as_str(),
                    fix.to.as_str(),
                    fix.held,
                )
            })
            .collect();
        assert_eq!(
            fixes,
            [("adsys", "1", "3", false), ("libc6", "1", "2", true)]
        );
        assert_eq!(updates.others, 1);
        assert_eq!(updates.source_changed_at, Some(1_798_190_000));
        assert_eq!(state.support.release, "Ubuntu 24.04.5 LTS");
        assert_eq!(state.support.ends.as_deref(), Some("2029-05-31"));
        assert_eq!(state.support.extended_ends, None);
        assert_eq!(state.now, Some(1_798_200_000));
        assert!(state.auto_updates.is_some());
    }

    /// Нет оснований — нет и ответа «исправлений нет».
    #[test]
    fn no_fixes_is_said_only_with_grounds() {
        let answer = |output: &str| parse(output, "M").updates.unwrap().answer;
        let quiet = "M manager\napt\nM upgrades\nListing...\nM lists\n5\nM sources\n5\n";
        assert_eq!(answer(quiet), SecurityAnswer::Known);
        assert_eq!(
            answer(&quiet.replace("M sources\n5\n", "M sources\n")),
            SecurityAnswer::NoSource
        );
        assert_eq!(
            answer(&quiet.replace("M lists\n5", "M lists\nmissing")),
            SecurityAnswer::NoLists
        );
        assert_eq!(
            answer(&quiet.replace("M upgrades\nListing...", "M failed\nE: broken")),
            SecurityAnswer::Unread
        );
        // Оборванный ответ.
        assert_eq!(answer("M manager\napt\n"), SecurityAnswer::Unread);
        let alpine = "M manager\napk\nM upgrades\nmusl-1.2.5-r4 aarch64 {musl} (MIT) [upgradable from: musl-1.2.5-r3]\nM lists\n5\n";
        let read = parse(alpine, "M");
        let updates = read.updates.unwrap();
        assert_eq!(updates.answer, SecurityAnswer::Untold);
        assert_eq!((updates.fixes.len(), updates.others), (0, 1));
        assert!(read.auto_updates.is_none());
    }

    /// Чужой менеджер назван, а остальное о сервере всё равно прочитано.
    #[test]
    fn another_manager_is_named() {
        let state = parse(
            "M manager\ndnf\nM now\n5\nM release\nalmalinux\n\nAlmaLinux 9.9\nM support-end\n2032-06-01\nM kernel-running\n5.14\nM reboot-tool\n1\n",
            "M",
        );
        assert_eq!((state.manager, state.manager_name.as_str()), (None, "dnf"));
        assert!(state.updates.is_none() && state.auto_updates.is_none());
        assert_eq!(state.support.release, "AlmaLinux 9.9");
        assert_eq!(state.support.ends.as_deref(), Some("2032-06-01"));
    }

    /// Срок Debian — два дня; слово, не похожее на день, сроком не становится.
    #[test]
    fn the_end_of_support_is_read() {
        let table = "M support\nversion,codename,series,created,release,eol,eol-lts,eol-elts\n12,Bookworm,bookworm,2021-08-14,2023-06-10,2026-07-11,2028-06-30,2033-06-30\n";
        let support = support_of(&sections(table, "M"));
        assert_eq!(support.ends.as_deref(), Some("2026-07-11"));
        assert_eq!(support.extended_ends.as_deref(), Some("2028-06-30"));
        for odd in [
            "soon",
            "2030-13-01",
            "2030-02-31",
            "+12030-01-01",
            "-0001-01-01",
        ] {
            assert_eq!(day(odd), None, "{odd}");
        }
        // Строки о выпуске в таблице не нашлось.
        let none = support_of(&sections("M support\nversion,codename,series,eol\n", "M"));
        assert_eq!(none.ends, None);
    }
}
