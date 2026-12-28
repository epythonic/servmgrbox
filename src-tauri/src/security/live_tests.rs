//! Раздел на настоящих серверах: Debian с systemd и APT (`sbx-debian-systemd`),
//! Debian с обычным пользователем (`sbx-debian-logind`), Alpine и Docker. Пакеты
//! `pt-*` и источник исправлений берутся из `scripts/packages/make-apt-repo.sh`.
//! Серверы и запуск описаны в `remote_write::live_tests`.

use super::*;
use crate::app_error::Refusal;
use crate::package_manager::PackageManager;
use crate::package_upgrades::SecurityAnswer;
use crate::packages;
use crate::packages::{PackageChange, PackageOutcome};
use crate::remote_write::live_tests::firewall_server_turn;
use crate::security::{AutoProblem, OutdatedOwner};
use crate::security_failure::{SecurityFailure, SecurityReason};
use crate::server_call::ServerCall;
use crate::ssh::live_tests::{docker_server, fw_server, logind_server, systemd_server, Live};
use crate::sudo::RightsGap;

/// Ставит старые версии и убирает то, что оставили тесты.
const CLEAN: &str = "export DEBIAN_FRONTEND=noninteractive; systemctl stop zz-old; rm -f /etc/systemd/system/zz-old.service /usr/local/bin/zz-old /usr/bin/unattended-upgrade /etc/apt/apt.conf.d/20auto-upgrades /etc/apt/apt.conf.d/50unattended-upgrades /etc/apt/apt.conf.d/99local; systemctl daemon-reload; apt-mark unhold $(dpkg-query -W -f='${Package} ' 'pt-*'); dpkg --force-all -P $(dpkg-query -W -f='${Package} ' 'pt-*'); apt-get update; apt-get install -y --allow-downgrades pt-fix=1.0 pt-only=1.0 pt-app=1.0 pt-lib=1.0; apt-mark auto pt-only; true";

/// Команда от root по соединению приложения.
fn sh(live: &Live, server: &str, command: &str) -> String {
    with_client(&ServerCall::new(&live.store, server), |client, _| {
        client.exec(command)
    })
    .unwrap()
    .stdout
    .trim()
    .to_string()
}

/// Исправление под новой версией названо здесь и в «Пакетах», а ставятся только
/// исправления.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_only_fixes_are_found_and_installed() {
    let (live, server, _turn) = systemd_server();
    sh(&live, &server, CLEAN);
    let read = state(&ServerCall::new(&live.store, &server)).unwrap();
    assert_eq!(read.manager, Some(PackageManager::Apt));
    let updates = read.updates.unwrap();
    assert_eq!(updates.answer, SecurityAnswer::Known);
    let names: Vec<_> = updates.fixes.iter().map(|fix| fix.name.as_str()).collect();
    assert_eq!(names, ["pt-fix", "pt-only"]);
    // pt-app и pt-lib; servmgrbox-demo мог остаться старым после других тестов.
    assert!(updates.others >= 2);
    assert!(updates.source_changed_at.is_some() && read.now.is_some());
    let marked: Vec<String> = packages::state(&ServerCall::new(&live.store, &server))
        .unwrap()
        .packages
        .into_iter()
        .filter(|one| {
            one.upgrade
                .as_ref()
                .is_some_and(|up| up.security == Some(true))
        })
        .map(|one| one.name)
        .collect();
    assert_eq!(marked, ["pt-fix", "pt-only"]);

    let change = PackageChange::UpgradeSecurity;
    let plan = packages::plan(&ServerCall::new(&live.store, &server), &change).unwrap();
    assert!(plan.upgrades.iter().all(|one| one.security == Some(true)));
    let outcome =
        packages::change(&ServerCall::new(&live.store, &server), &change, &plan.lines).unwrap();
    assert!(
        matches!(outcome, PackageOutcome::Done { .. }),
        "{outcome:?}"
    );
    let after = state(&ServerCall::new(&live.store, &server))
        .unwrap()
        .updates
        .unwrap();
    assert!(after.fixes.is_empty() && after.answer == SecurityAnswer::Known);
    assert!(after.others >= 2);
    assert_eq!(sh(&live, &server, "apt-mark showauto pt-only"), "pt-only");
    sh(&live, &server, CLEAN);
}

/// Настройка включается, только если есть кому ставить; прочие строки файла целы,
/// а мешающий файл назван.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_automatic_updates_are_switched_and_checked() {
    let (live, server, _turn) = systemd_server();
    sh(&live, &server, CLEAN);
    let set = |enabled| set_auto_updates(&ServerCall::new(&live.store, &server), enabled);
    let refused = SecurityFailure::of(&set(true).unwrap_err())
        .cloned()
        .unwrap();
    assert_eq!(refused.reason, SecurityReason::ProgramMissing);
    let path = "/etc/apt/apt.conf.d/20auto-upgrades";
    assert_eq!(sh(&live, &server, &format!("ls {path} 2>/dev/null")), "");

    sh(&live, &server, &format!("printf '#!/bin/sh\\n' > /usr/bin/unattended-upgrade; chmod 755 /usr/bin/unattended-upgrade; printf '// mine\\nAPT::Periodic::AutocleanInterval \"7\";' > {path}"));
    let AutoUpdatesOutcome::Read {
        auto_updates,
        overridden_by,
    } = set(true).unwrap()
    else {
        panic!("the outcome is unknown");
    };
    // Включено, но источник исправлений программе не разрешён.
    assert_eq!(auto_updates.problems, [AutoProblem::SourcesExcluded]);
    assert_eq!(auto_updates.skipped_sources, ["stable-security"]);
    assert_eq!(overridden_by, None);
    sh(&live, &server, "echo 'Unattended-Upgrade::Origins-Pattern { \"label=Test-Security\"; };' > /etc/apt/apt.conf.d/50unattended-upgrades");
    let read = state(&ServerCall::new(&live.store, &server)).unwrap();
    assert_eq!(read.auto_updates.unwrap().problems, []);
    assert_eq!(
        sh(&live, &server, &format!("cat {path}; stat -c %a {path}")),
        "// mine\nAPT::Periodic::AutocleanInterval \"7\";\nAPT::Periodic::Update-Package-Lists \"1\";\nAPT::Periodic::Unattended-Upgrade \"1\";\n644"
    );

    let AutoUpdatesOutcome::Read { auto_updates, .. } = set(false).unwrap() else {
        panic!("the outcome is unknown");
    };
    assert_eq!(auto_updates.problems, [AutoProblem::SwitchedOff]);

    sh(
        &live,
        &server,
        "echo 'APT { Periodic { Unattended-Upgrade \"0\"; }; };' > /etc/apt/apt.conf.d/99local",
    );
    let AutoUpdatesOutcome::Read {
        auto_updates,
        overridden_by,
    } = set(true).unwrap()
    else {
        panic!("the outcome is unknown");
    };
    assert!(!auto_updates.switched_on);
    assert_eq!(
        overridden_by.as_deref(),
        Some("/etc/apt/apt.conf.d/99local")
    );
    assert_eq!(
        sh(
            &live,
            &server,
            "ls -A /etc/apt/apt.conf.d | grep servmgrbox"
        ),
        ""
    );
    sh(&live, &server, CLEAN);
}

/// Служба, чей файл заменили, названа и после перезапуска исчезает.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_service_with_an_old_file_is_named() {
    let (live, server, _turn) = systemd_server();
    sh(&live, &server, CLEAN);
    sh(&live, &server, "cp /bin/sleep /usr/local/bin/zz-old; printf '[Service]\\nExecStart=/usr/local/bin/zz-old 600\\n' > /etc/systemd/system/zz-old.service; systemctl daemon-reload; systemctl start zz-old; cp /bin/sleep /usr/local/bin/zz-new; mv /usr/local/bin/zz-new /usr/local/bin/zz-old");
    let named = || {
        let read = outdated(&ServerCall::new(&live.store, &server)).unwrap();
        assert!(read.complete && read.gap.is_none(), "{read:?}");
        read.programs.into_iter().find(|one| one.name == "zz-old")
    };
    let found = named().unwrap();
    let OutdatedOwner::Service { unit } = &found.owner else {
        panic!("{found:?}");
    };
    assert_eq!((unit.name.as_str(), unit.user), ("zz-old.service", false));
    assert_eq!(
        (found.processes, found.files),
        (1, vec!["/usr/local/bin/zz-old".to_string()])
    );
    sh(&live, &server, "systemctl restart zz-old");
    assert_eq!(named(), None);
    sh(&live, &server, CLEAN);
}

/// Пользователь без root видит состояние, но не меняет его, а о чужих процессах
/// узнаёт, что они не прочитаны.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_without_root_nothing_changes_and_it_is_told() {
    let Some((live, root, _turn)) = logind_server() else {
        return;
    };
    let plain = live.trusted_server_as(2228, "plain").id;
    assert!(state(&ServerCall::new(&live.store, &plain))
        .unwrap()
        .auto_updates
        .is_some());
    let error = set_auto_updates(&ServerCall::new(&live.store, &plain), false).unwrap_err();
    let refused = SecurityFailure::of(&error).unwrap();
    assert_eq!(refused.reason, SecurityReason::NeedsRoot);
    let path = "/etc/apt/apt.conf.d/20auto-upgrades";
    assert_eq!(sh(&live, &root, &format!("ls {path} 2>/dev/null")), "");
    let read = outdated(&ServerCall::new(&live.store, &plain)).unwrap();
    assert!(!read.complete);
    assert_eq!(read.gap.unwrap().reason, RightsGap::NeedsRoot);

    // Через sudo без пароля файл появляется и принадлежит root.
    let admin = live.trusted_server_as(2228, "fwadmin").id;
    set_auto_updates(&ServerCall::new(&live.store, &admin), false).unwrap();
    assert_eq!(
        sh(
            &live,
            &root,
            &format!("cat {path}; stat -c '%U %a' {path}; rm {path}")
        ),
        "APT::Periodic::Unattended-Upgrade \"0\";\nroot 644"
    );
}

/// Alpine не говорит об уязвимостях, и включать на нём нечего; пароль sudo
/// подходит и здесь.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_alpine_does_not_tell_about_fixes() {
    let _turn = firewall_server_turn();
    let (live, _) = fw_server();
    let user = live.trusted_server_as(2224, "fwpass").id;
    let read = state(&ServerCall::new(&live.store, &user)).unwrap();
    assert_eq!(read.updates.unwrap().answer, SecurityAnswer::Untold);
    assert!(read.auto_updates.is_none());
    // Root найден. Прочитано при этом не всё: контейнеру не дано право SYS_PTRACE, и
    // процессы соединения `fwpass` закрыты даже от root.
    let read = outdated(&ServerCall::new(&live.store, &user)).unwrap();
    assert!(read.gap.is_none() && !read.complete, "{read:?}");
    let error = set_auto_updates(&ServerCall::new(&live.store, &user), true).unwrap_err();
    assert_eq!(
        SecurityFailure::of(&error).unwrap().reason,
        SecurityReason::Unsupported
    );
}

/// Процесс контейнера с заменённым файлом не выдаётся за программу сервера.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_container_is_not_a_program_of_the_server() {
    let Some((live, server, _turn)) = docker_server() else {
        return;
    };
    // Имя busybox в начале нужно самому BusyBox: иначе он ищет программу внутри
    // себя.
    sh(&live, &server, "docker run -d --name zz alpine:3 sh -c 'cp /bin/busybox /usr/bin/busybox-in; busybox-in sleep 600 & sleep 1; rm /usr/bin/busybox-in; wait'; cp /bin/busybox /usr/bin/busybox-out; nohup busybox-out sleep 600 >/dev/null 2>&1 & sleep 3; rm /usr/bin/busybox-out");
    let read = outdated(&ServerCall::new(&live.store, &server)).unwrap();
    let names: Vec<_> = read.programs.iter().map(|one| one.name.as_str()).collect();
    assert!(names.contains(&"busybox-out"), "{names:?}");
    assert!(!names.contains(&"busybox-in"), "{names:?}");
    assert!(sh(&live, &server, "cat /proc/[0-9]*/comm").contains("busybox-in"));
    sh(&live, &server, "docker rm -f zz; pkill busybox-out");
}
