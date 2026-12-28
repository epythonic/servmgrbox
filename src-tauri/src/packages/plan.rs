//! План изменения: что сделает менеджер сервера и можно ли на это согласиться.
//!
//! Менеджер отвечает кодом 0 и на план, который пользователь не просил:
//! `apk del` оставляет нужный другим пакет, `apt-get install имя-` удаляет.
//! Поэтому план проверяется по строкам, а не по коду.

use super::read::{script, state};
use super::{apk, apt, change_words, check_name};
use crate::package_failure::{PackageFailure, PackageReason};
use crate::package_manager::{PackageManager, PackageWork};
use crate::packages::{
    PackageChange, PackagePlan, PackageState, PackageUpgrade, PlannedPackage, StayingPackage,
};
use crate::script_output::{new_mark, sections};
use crate::ssh::Limits;
use crate::ssh::SshClient;
use crate::AppError;
use std::collections::HashSet;

/// Скрипт плана; тот же файл проверяют сценарии в `scripts/packages/`.
const PLAN_SCRIPT: &str = include_str!("../scripts/package_plan.sh");
/// Предел вывода: план обновления выпуска занимает сотни килобайт.
const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;
/// Пакет, в котором лежит сам apk.
const APK_ITSELF: &str = "apk-tools";
/// Код apk, когда он отказывается работать без части репозиториев.
const APK_UNAVAILABLE: &str = "99";

/// Что строка плана делает с пакетом.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    Install(PlannedPackage),
    Upgrade(PlannedPackage),
    Remove(PlannedPackage),
}

/// Имя пакета без архитектуры: в нём сервер называет защищённые пакеты.
fn bare(name: &str) -> &str {
    name.split(':').next().unwrap_or(name)
}

/// Имена пакетов плана.
fn names(packages: &[PlannedPackage]) -> Vec<String> {
    packages
        .iter()
        .map(|package| package.name.clone())
        .collect()
}

/// Есть ли пакет среди перечисленных.
fn has(packages: &[PlannedPackage], name: &str) -> bool {
    packages.iter().any(|package| package.name == name)
}

/// Отказывает до построения плана, если его незачем строить: менеджер занят
/// или оборван, пакета нет, он удержан.
fn check_state(state: &PackageState, change: &PackageChange) -> Result<(), PackageFailure> {
    if let PackageWork::Busy { program } = &state.work {
        return Err(PackageFailure::about(
            PackageReason::Busy,
            program.iter().cloned().collect(),
            "",
        ));
    }
    if state.interrupted && *change != PackageChange::Finish {
        return Err(PackageFailure::about(
            PackageReason::Interrupted,
            state.unfinished.clone(),
            "",
        ));
    }
    // apk не говорит, что закрывает уязвимости: «только исправлений» у него нет.
    if *change == PackageChange::UpgradeSecurity && state.manager == PackageManager::Apk {
        return Err(PackageFailure::about(
            PackageReason::Rejected,
            Vec::new(),
            "apk does not tell which upgrades fix vulnerabilities",
        ));
    }
    let (PackageChange::Upgrade { name } | PackageChange::Remove { name }) = change else {
        return Ok(());
    };
    let Some(package) = state.packages.iter().find(|package| package.name == *name) else {
        return Err(PackageFailure::named(PackageReason::NotFound, name));
    };
    if package.held && matches!(change, PackageChange::Upgrade { .. }) {
        return Err(PackageFailure::named(PackageReason::Held, name));
    }
    Ok(())
}

/// Последние строки ответа менеджера без рассказа о ходе чтения.
fn told(answer: &[&str]) -> String {
    let lines: Vec<&str> = answer
        .iter()
        .copied()
        .filter(|line| {
            !line.trim().is_empty()
                && !["Reading ", "Building ", "Calculating ", "NOTE: ", "      "]
                    .iter()
                    .any(|noise| line.starts_with(noise))
        })
        .collect();
    lines[lines.len().saturating_sub(20)..].join("\n")
}

/// Собирает план из ответа скрипта и отказывает, если он не о том, о чём
/// просили, или отрезал бы доступ к серверу.
fn parse(
    output: &str,
    mark: &str,
    state: &PackageState,
    change: &PackageChange,
) -> Result<PackagePlan, PackageFailure> {
    let parts = sections(output, mark);
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let answer = lines("answer");
    let rejected = || PackageFailure::about(PackageReason::Rejected, Vec::new(), &told(answer));

    let mut plan = PackagePlan {
        lines: lines("lines").iter().map(ToString::to_string).collect(),
        ..PackagePlan::default()
    };
    for line in lines("lines") {
        let step = match state.manager {
            PackageManager::Apt => apt::step(line),
            PackageManager::Apk => apk::step(line),
        };
        match step {
            Some(Step::Install(package)) => plan.installs.push(package),
            Some(Step::Upgrade(package)) => plan.upgrades.push(package),
            Some(Step::Remove(package)) => plan.removals.push(package),
            // Согласиться можно только на то, что понятно целиком.
            None => {
                return Err(PackageFailure::about(
                    PackageReason::Rejected,
                    Vec::new(),
                    line,
                ))
            }
        }
    }

    // Строка плана называет источник только новой версии, а список обновлений
    // знает и об исправлении под ней.
    for package in &mut plan.upgrades {
        let known = state.packages.iter().find(|one| one.name == package.name);
        if let Some(upgrade) = known.and_then(|one| one.upgrade.as_ref()) {
            package.security = upgrade.security;
        }
    }

    match change {
        PackageChange::Install { name } if !has(&plan.installs, name) => {
            if state.packages.iter().any(|package| package.name == *name) {
                return Err(PackageFailure::named(PackageReason::Changed, name));
            }
            if !parts.contains_key("known") {
                return Err(PackageFailure::named(PackageReason::NotFound, name));
            }
            return Err(rejected());
        }
        PackageChange::Upgrade { name } if !has(&plan.upgrades, name) => return Err(rejected()),
        PackageChange::Remove { name } if !has(&plan.removals, name) => {
            let needed_by = apk::needed_by(answer, name);
            if state.manager == PackageManager::Apk && !needed_by.is_empty() {
                return Err(PackageFailure::about(PackageReason::Needed, needed_by, ""));
            }
            return Err(rejected());
        }
        PackageChange::UpgradeAll | PackageChange::UpgradeSecurity if lines("code") != ["0"] => {
            if state.manager == PackageManager::Apk && lines("code") == [APK_UNAVAILABLE] {
                return Err(PackageFailure::about(
                    PackageReason::ListsUnavailable,
                    Vec::new(),
                    &told(answer),
                ));
            }
            return Err(rejected());
        }
        PackageChange::UpgradeAll | PackageChange::UpgradeSecurity | PackageChange::Finish
            if !plan.removals.is_empty() =>
        {
            return Err(PackageFailure::about(
                PackageReason::WouldRemove,
                names(&plan.removals),
                "",
            ));
        }
        _ => {}
    }

    // На план APT согласен, а от изменения удержанного откажется: ключа
    // `--allow-change-held-packages` приложение не даёт.
    if state.manager == PackageManager::Apt {
        let held: Vec<String> = names(&plan.removals)
            .into_iter()
            .chain(names(&plan.upgrades))
            .filter(|name| {
                let mut packages = state.packages.iter();
                packages.any(|package| package.held && package.name == *name)
            })
            .collect();
        if !held.is_empty() && *change != PackageChange::Finish {
            return Err(PackageFailure::about(PackageReason::Held, held, ""));
        }
    }

    let guard: Vec<(&str, &str)> = lines("guard")
        .iter()
        .filter_map(|line| line.split_once(' '))
        .collect();
    let guarded: HashSet<&str> = guard.iter().map(|(_, name)| *name).collect();
    let lost: Vec<String> = names(&plan.removals)
        .into_iter()
        .filter(|name| guarded.contains(bare(name)))
        .collect();
    if !lost.is_empty() {
        return Err(PackageFailure::about(PackageReason::Protected, lost, ""));
    }
    plan.access_unknown = !plan.removals.is_empty() && (guard.is_empty() || guarded.contains("?"));

    let size = |word: &str| -> Option<u64> {
        lines("space")
            .iter()
            .find_map(|line| line.strip_prefix(word)?.trim().parse().ok())
    };
    plan.download_bytes = size("download ");
    if let (Some(needed), Some(free)) = (plan.download_bytes, size("free ")) {
        if needed > free {
            return Err(PackageFailure::about(
                PackageReason::NoSpace,
                Vec::new(),
                "",
            ));
        }
    }

    let staying: Option<fn(&PackageUpgrade) -> bool> = match change {
        PackageChange::UpgradeAll => Some(|_| true),
        PackageChange::UpgradeSecurity => Some(|upgrade| upgrade.security == Some(true)),
        _ => None,
    };
    if let Some(expected) = staying {
        plan.approximate = state.manager == PackageManager::Apk && has(&plan.upgrades, APK_ITSELF);
        plan.staying = state
            .packages
            .iter()
            .filter(|package| package.upgrade.as_ref().is_some_and(expected))
            .filter(|package| !has(&plan.upgrades, &package.name))
            .map(|package| StayingPackage {
                name: package.name.clone(),
                held: package.held,
            })
            .collect();
    }
    Ok(plan)
}

/// Строит план изменения. Ничего не меняет, root не нужен.
pub(super) fn build(
    client: &mut SshClient,
    change: &PackageChange,
) -> Result<PackagePlan, AppError> {
    let (kind, name) = change_words(change);
    if let Some(name) = name {
        check_name(name)?;
    }
    let state = state(client)?;
    check_state(&state, change)?;
    let mark = new_mark();
    let arguments: Vec<&str> = [mark.as_str(), kind].into_iter().chain(name).collect();
    let output = client.read_script(
        &script(PLAN_SCRIPT),
        &arguments,
        Limits::of_output(OUTPUT_LIMIT),
    )?;
    parse(&output, &mark, &state, change).map_err(AppError::from)
}

#[cfg(test)]
mod tests {
    use super::super::testing::{package, state_with};
    use super::*;

    /// Установка пакета.
    fn install(name: &str) -> PackageChange {
        PackageChange::Install {
            name: name.to_string(),
        }
    }

    /// Удаление пакета.
    fn remove(name: &str) -> PackageChange {
        PackageChange::Remove {
            name: name.to_string(),
        }
    }

    /// План по строкам менеджера; SSH-сервер, оболочка и sudo известны.
    fn plan(
        manager: PackageManager,
        lines: &str,
        rest: &str,
        change: &PackageChange,
    ) -> Result<PackagePlan, PackageFailure> {
        let state = state_with(
            manager,
            vec![
                package("pt-lib", "1.0", Some("2.0"), false),
                package("pt-held", "1.0", Some("2.0"), true),
            ],
        );
        let output = format!("M code\n0\nM lines\n{lines}\nM guard\nsshd openssh-server\nshell bash\nsudo sudo\nmanager apt\nessential dpkg\n{rest}");
        parse(&output.replace("\n\n", "\n"), "M", &state, change)
    }

    /// Чужие пакеты видны в плане удаления.
    #[test]
    fn a_removal_shows_who_goes_with_it() {
        let read = plan(
            PackageManager::Apt,
            "Remv pt-app [1.0]\nRemv pt-lib [1.0]",
            "",
            &remove("pt-lib"),
        )
        .unwrap();
        assert_eq!(names(&read.removals), ["pt-app", "pt-lib"]);
        assert_eq!(read.lines, ["Remv pt-app [1.0]", "Remv pt-lib [1.0]"]);
        assert!(!read.access_unknown);
    }

    /// План, который отрезает доступ, отклоняется, сколько бы пакетов в нём ни
    /// было; чужая архитектура имени не прячет.
    #[test]
    fn access_is_protected() {
        for lost in ["openssh-server", "sudo", "bash:arm64", "dpkg"] {
            let lines = format!("Remv {lost} [1]\nRemv pt-lib [1.0]");
            let failure = plan(PackageManager::Apt, &lines, "", &remove("pt-lib")).unwrap_err();
            assert_eq!(failure.reason, PackageReason::Protected);
            assert_eq!(failure.names, [lost]);
        }
        let upgrade = plan(
            PackageManager::Apt,
            "Inst openssh-server [1] (2 Debian:12 [arm64])",
            "",
            &PackageChange::UpgradeAll,
        );
        assert_eq!(names(&upgrade.unwrap().upgrades), ["openssh-server"]);
    }

    /// APT согласен с планом, который трогает удержанный пакет, а от самого
    /// изменения отказался бы. apk закреплённый удаляет.
    #[test]
    fn a_held_package_is_not_touched_by_apt() {
        for lines in [
            "Remv pt-held [1.0]\nRemv pt-lib [1.0]",
            "Inst pt-held [1.0] (2.0 x [all])\nRemv pt-lib [1.0]",
        ] {
            let failure = plan(PackageManager::Apt, lines, "", &remove("pt-lib")).unwrap_err();
            assert_eq!(failure.reason, PackageReason::Held);
            assert_eq!(failure.names, ["pt-held"]);
        }
        let line = "Purging pt-held (1.0)";
        assert!(plan(PackageManager::Apk, line, "", &remove("pt-held")).is_ok());
    }

    /// Неизвестный владелец SSH-сервера важен только при удалении.
    #[test]
    fn an_unknown_owner_is_told() {
        let removal = plan(
            PackageManager::Apt,
            "Remv pt-lib [1.0]",
            "M guard\nshell ?\n",
            &remove("pt-lib"),
        );
        assert!(removal.unwrap().access_unknown);
        let install = plan(
            PackageManager::Apt,
            "Inst jq (1 Debian:12 [arm64])",
            "M guard\nshell ?\n",
            &install("jq"),
        );
        assert!(!install.unwrap().access_unknown);
    }

    /// План не о том, о чём просили, не показывается.
    #[test]
    fn a_plan_about_something_else_is_refused() {
        let reason = |manager, lines: &str, rest: &str, change: &PackageChange| {
            plan(manager, lines, rest, change).unwrap_err()
        };
        let hidden = reason(
            PackageManager::Apt,
            "Remv pt-lib [1.0]",
            "",
            &install("pt-lib-"),
        );
        assert_eq!(hidden.reason, PackageReason::NotFound);
        let present = reason(PackageManager::Apt, "", "", &install("pt-lib"));
        assert_eq!(present.reason, PackageReason::Changed);
        let broken = reason(
            PackageManager::Apt,
            "",
            "M known\nM answer\nReading package lists...\nE: Unable to correct problems\n",
            &install("jq"),
        );
        assert_eq!(broken.reason, PackageReason::Rejected);
        assert_eq!(broken.detail, "E: Unable to correct problems");
        let odd = reason(
            PackageManager::Apk,
            "Teleporting jq (1-r0)",
            "",
            &install("jq"),
        );
        assert_eq!(odd.detail, "Teleporting jq (1-r0)");
    }

    /// `apk del` с кодом 0 ничего не удалил, а оставшийся пакет обновил бы.
    #[test]
    fn a_package_needed_by_others_is_not_removed() {
        let failure = plan(
            PackageManager::Apk,
            "Upgrading pt-lib (1.0-r0 -> 2.0-r0)",
            "M answer\nWorld updated, but the following packages are not removed due to:\n  pt-lib: pt-app\n",
            &remove("pt-lib"),
        )
        .unwrap_err();
        assert_eq!(failure.reason, PackageReason::Needed);
        assert_eq!(failure.names, ["pt-app"]);
    }

    /// Обновление всего: удаления отклонены, оставшиеся перечислены, а
    /// обновление самого apk делает план приблизительным.
    #[test]
    fn an_upgrade_of_everything_is_described() {
        let all = PackageChange::UpgradeAll;
        let read = plan(
            PackageManager::Apk,
            "Upgrading apk-tools (3-r0 -> 4-r0)\nUpgrading pt-lib (1.0 -> 2.0)",
            "",
            &all,
        )
        .unwrap();
        assert!(read.approximate);
        assert_eq!(
            read.staying,
            [StayingPackage {
                name: "pt-held".to_string(),
                held: true
            }]
        );
        let failure = plan(PackageManager::Apt, "Remv pt-app [1.0]", "", &all).unwrap_err();
        assert_eq!(failure.reason, PackageReason::WouldRemove);
        let refused = |manager| {
            let output = "M code\n99\nM lines\nM answer\nERROR: Not continuing\n";
            parse(output, "M", &state_with(manager, Vec::new()), &all).unwrap_err()
        };
        let failure = refused(PackageManager::Apk);
        assert_eq!(failure.reason, PackageReason::ListsUnavailable);
        assert_eq!(failure.detail, "ERROR: Not continuing");
        assert_eq!(refused(PackageManager::Apt).reason, PackageReason::Rejected);
    }

    /// План одних исправлений: отметка берётся из списка обновлений, даже если
    /// строка плана её не знает; оставшееся исправление названо, обычное
    /// обновление — нет, а удаление и apk отклонены.
    #[test]
    fn only_fixes_are_planned() {
        let with = |name: &str, security: Option<bool>, held: bool| {
            let mut one = package(name, "1.0", Some("2.0"), held);
            if let Some(upgrade) = &mut one.upgrade {
                upgrade.security = security;
            }
            one
        };
        let state = state_with(
            PackageManager::Apt,
            vec![
                with("pt-fix", Some(true), false),
                with("pt-held", Some(true), true),
                with("pt-app", Some(false), false),
            ],
        );
        let change = PackageChange::UpgradeSecurity;
        let read = |lines: &str| {
            let output = format!("M code\n0\nM lines\n{lines}\nM guard\nsshd openssh-server\n");
            parse(&output, "M", &state, &change)
        };
        let plan = read("Inst pt-fix [1.0] (2.0 localhost [all])").unwrap();
        assert_eq!(plan.upgrades[0].security, Some(true));
        let staying: Vec<_> = plan
            .staying
            .iter()
            .map(|one| (one.name.as_str(), one.held))
            .collect();
        assert_eq!(staying, [("pt-held", true)]);
        let refused =
            read("Inst pt-fix [1.0] (2.0 localhost [all])\nRemv pt-app [1.0]").unwrap_err();
        assert_eq!(refused.reason, PackageReason::WouldRemove);
        // Отказ менеджера — не «ставить нечего».
        let broken = "M code\n100\nM lines\nM answer\nE: Unmet dependencies\n";
        let failure = parse(broken, "M", &state, &change).unwrap_err();
        assert_eq!(failure.reason, PackageReason::Rejected);
        assert_eq!(failure.detail, "E: Unmet dependencies");
        let alpine = state_with(PackageManager::Apk, Vec::new());
        assert!(check_state(&alpine, &change).is_err());
        assert!(check_state(&state, &change).is_ok());
    }

    /// Не хватает места — отказ до начала.
    #[test]
    fn a_full_disk_stops_the_change() {
        let space = |free: u64| {
            plan(
                PackageManager::Apt,
                "Inst jq (1 Debian:12 [arm64])",
                &format!("M space\ndownload 1000\nfree {free}\n"),
                &install("jq"),
            )
        };
        assert_eq!(space(1000).unwrap().download_bytes, Some(1000));
        assert_eq!(space(999).unwrap_err().reason, PackageReason::NoSpace);
    }

    /// До плана отказывают занятость, оборванная работа и удержание.
    #[test]
    fn the_state_is_checked_first() {
        let upgrade = |name: &str| PackageChange::Upgrade {
            name: name.to_string(),
        };
        let mut state = state_with(
            PackageManager::Apt,
            vec![package("pt-held", "1.0", Some("2.0"), true)],
        );
        let reason = |state: &PackageState, change: &PackageChange| {
            check_state(state, change).unwrap_err().reason
        };
        assert_eq!(reason(&state, &upgrade("pt-held")), PackageReason::Held);
        assert_eq!(reason(&state, &remove("gone")), PackageReason::NotFound);
        assert_eq!(check_state(&state, &remove("pt-held")), Ok(()));
        state.interrupted = true;
        assert_eq!(reason(&state, &install("jq")), PackageReason::Interrupted);
        assert_eq!(check_state(&state, &PackageChange::Finish), Ok(()));
        state.work = PackageWork::Busy { program: None };
        assert_eq!(reason(&state, &PackageChange::Finish), PackageReason::Busy);
    }
}
