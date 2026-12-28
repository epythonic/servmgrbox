//! Раздел на настоящих серверах: Debian с APT (`sbx-debian-systemd`) и Alpine с
//! apk (`sbx-alpine-fw`, через sudo с паролем). Пакеты `pt-*` берутся из
//! местных репозиториев (`scripts/packages/make-*-repo.sh`). Серверы и запуск
//! описаны в `remote_write::live_tests`.

use super::*;
use crate::app_error::Refusal;
use crate::package_manager::{PackageManager, PackageWork};
use crate::remote_write::live_tests::firewall_server_turn;
use crate::server_call::ServerCall;
use crate::ssh::cancel_operation;
use crate::ssh::live_tests::{fw_server, systemd_server, Live};
use crate::AppError;
use std::sync::MutexGuard;
use std::time::Duration;

/// Убирает с Debian всё, что оставили тесты, и ставит старые версии.
const CLEAN_DEBIAN: &str = "export DEBIAN_FRONTEND=noninteractive; rm -f /etc/pt-allow /etc/apt/sources.list.d/dead.list; touch /etc/pt-allow; dpkg --configure -a; apt-mark unhold pt-held; dpkg --force-all -P $(dpkg-query -W -f='${Package} ' 'pt-*'); rm -f /etc/pt-allow /var/log/pt-slow; apt-get update; apt-get install -y --allow-downgrades servmgrbox-demo=1.0 pt-lib=1.0 pt-app=1.0 pt-held=1.0; apt-mark auto pt-lib; apt-mark hold pt-held; true";
/// То же для Alpine; репозиторий с новыми версиями подключается после.
const CLEAN_ALPINE: &str = "rm -f /etc/pt-allow /var/log/pt-slow; echo /srv/pt/old > /etc/apk/repositories; apk update; sed -i '/^pt-/d' /etc/apk/world; apk del pt-app pt-lib pt-grow pt-extra pt-foe pt-slow pt-bad pt-c++ pt-held; apk fix; apk add pt-app pt-held; rm -f /etc/pt-lib/main.conf.apk-new; sed -i 's/^pt-held$/pt-held=1.0-r0/' /etc/apk/world; echo /srv/pt/new >> /etc/apk/repositories; apk update; true";
/// Обрывает соединение, по которому идёт установка: убивает на сервере процесс
/// sshd, от которого она запущена.
const CUT: &str = "sh -c 'p=$(pgrep -o -x apt-get || pgrep -o -x apk); while [ \"${p:-0}\" -gt 1 ]; do case $(cat /proc/$p/comm) in sshd*) kill -9 $p; echo cut; exit;; esac; p=$(sed -n \"s/^.*) [A-Za-z] \\([0-9]*\\) .*/\\1/p\" /proc/$p/stat); done'";

/// Сервер, на котором идёт тест.
struct Stand {
    live: Live,
    /// Профиль root: готовит и проверяет сервер.
    root: String,
    /// Профиль, от которого действует приложение.
    user: String,
    manager: PackageManager,
    _turn: MutexGuard<'static, ()>,
}

impl Stand {
    /// Debian; приложение вошло как root.
    fn debian() -> Self {
        let (live, root, turn) = systemd_server();
        let stand = Self {
            live,
            user: root.clone(),
            root,
            manager: PackageManager::Apt,
            _turn: turn,
        };
        stand.sh(CLEAN_DEBIAN);
        stand
    }

    /// Alpine; приложение получает root через sudo с паролем.
    fn alpine() -> Self {
        let turn = firewall_server_turn();
        let (live, root) = fw_server();
        let user = live.trusted_server_as(2224, "fwpass").id;
        let stand = Self {
            live,
            root,
            user,
            manager: PackageManager::Apk,
            _turn: turn,
        };
        stand.sh(CLEAN_ALPINE);
        stand
    }

    /// Команда от root по отдельному соединению.
    fn sh(&self, command: &str) -> String {
        with_client(
            &ServerCall::new(&self.live.store, &self.root),
            |client, _| client.exec(command),
        )
        .unwrap()
        .stdout
        .trim()
        .to_string()
    }

    /// Состояние глазами приложения.
    fn state(&self) -> PackageState {
        state(&ServerCall::new(&self.live.store, &self.user)).unwrap()
    }

    /// Версия установленного пакета без номера сборки Alpine.
    fn version(&self, name: &str) -> Option<String> {
        let packages = self.state().packages;
        let package = packages.into_iter().find(|package| package.name == name)?;
        Some(package.version.trim_end_matches("-r0").to_string())
    }

    /// План изменения.
    fn plan(&self, change: &PackageChange) -> Result<PackagePlan, AppError> {
        plan(&ServerCall::new(&self.live.store, &self.user), change)
    }

    /// План и согласие с ним.
    fn agree(&self, change: &PackageChange) -> Result<PackageOutcome, AppError> {
        let plan = self.plan(change)?;
        self.run(change, &plan, None)
    }

    /// Изменение по показанному плану.
    fn run(
        &self,
        what: &PackageChange,
        plan: &PackagePlan,
        operation: Option<&str>,
    ) -> Result<PackageOutcome, AppError> {
        let mut call = ServerCall::new(&self.live.store, &self.user);
        call.operation_id = operation.map(str::to_string);
        change(&call, what, &plan.lines)
    }

    /// Ждёт, пока менеджер на сервере закончит работу.
    fn wait(&self) {
        for _ in 0..40 {
            if self.state().work == PackageWork::Idle {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        panic!("the package manager is still busy");
    }

    /// Ждёт, пока медленная установка дойдёт до своего сценария.
    fn wait_for_slow(&self) {
        for _ in 0..80 {
            if !self.sh("cat /var/log/pt-slow 2>/dev/null").is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        panic!("the slow package did not start");
    }
}

/// Изменение об одном пакете.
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

/// Причина и имена отказа; тест падает, если отказа нет.
fn refusal<T: std::fmt::Debug>(result: Result<T, AppError>) -> (PackageReason, Vec<String>) {
    let error = result.unwrap_err();
    let failure = PackageFailure::of(&error).unwrap_or_else(|| panic!("{error}"));
    (failure.reason, failure.names.clone())
}

/// Имена пакетов плана.
fn names(packages: &[crate::packages::PlannedPackage]) -> Vec<&str> {
    packages
        .iter()
        .map(|package| package.name.as_str())
        .collect()
}

/// Выполнено ли изменение целиком.
fn is_done(outcome: &PackageOutcome) -> bool {
    matches!(outcome, PackageOutcome::Done { .. })
}

/// Прогоняет тест на обоих серверах одновременно.
fn on_both(test: impl Fn(&Stand) + Sync) {
    std::thread::scope(|scope| {
        scope.spawn(|| test(&Stand::debian()));
        scope.spawn(|| test(&Stand::alpine()));
    });
}

/// Список, поиск, сведения, установка, обновление и удаление на обоих
/// менеджерах.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_packages_are_found_installed_upgraded_and_removed() {
    on_both(|stand| {
        let store = &stand.live.store;
        let state = stand.state();
        assert_eq!(state.manager, stand.manager);
        assert!(state.upgrades_known, "{}", state.detail);
        assert_eq!(state.work, PackageWork::Idle);
        let find = |name: &str| state.packages.iter().find(|p| p.name == name).unwrap();
        let app = find("pt-app");
        assert_eq!(app.description, "Test package - with a dash");
        assert!(app.upgrade.as_ref().unwrap().version.starts_with("2.0"));
        assert!(find("pt-held").held);

        let found = search(&ServerCall::new(store, &stand.user), "PT-c++").unwrap();
        assert_eq!(found.packages[0].name, "pt-c++");
        assert!(!found.more);
        let read = details(&ServerCall::new(store, &stand.user), "pt-lib").unwrap();
        assert!(read.version.starts_with("2.0") || read.version.starts_with("1.0"));
        assert_eq!(read.homepage.as_deref(), Some("https://example.com/pt-lib"));
        assert_eq!(
            refusal(details(&ServerCall::new(store, &stand.user), "no-such")).0,
            PackageReason::NotFound
        );

        assert!(is_done(&stand.agree(&install("pt-c++")).unwrap()));
        assert_eq!(stand.version("pt-c++").as_deref(), Some("1.0"));

        let all = stand.plan(&PackageChange::UpgradeAll).unwrap();
        assert!(names(&all.upgrades).contains(&"pt-lib"));
        assert!(all.staying.iter().any(|p| p.name == "pt-held" && p.held));
        stand.sh("echo color=green > /etc/pt-lib/main.conf");
        let outcome = stand.agree(&PackageChange::Upgrade {
            name: "pt-lib".to_string(),
        });
        let PackageOutcome::Done { new_settings } = outcome.unwrap() else {
            panic!("the upgrade is not complete");
        };
        let new_settings = new_settings.unwrap();
        assert_eq!(new_settings.len(), 1);
        assert!(new_settings[0].starts_with("/etc/pt-lib/main.conf."));
        assert_eq!(stand.sh("cat /etc/pt-lib/main.conf"), "color=green");

        assert!(is_done(&stand.agree(&remove("pt-app")).unwrap()));
        assert_eq!(stand.version("pt-app"), None);
        let refresh = refresh(&ServerCall::new(store, &stand.user)).unwrap();
        assert!(refresh.complete, "{}", refresh.detail);
    });
}

/// Отказы: нужный другим пакет, доступ, удержание, чужой план, неизвестное имя.
/// Ничего не меняется.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_what_must_not_happen_is_refused() {
    on_both(|stand| {
        let before = stand.state().packages;
        match stand.manager {
            PackageManager::Apt => {
                let plan = stand.plan(&remove("pt-lib")).unwrap();
                assert_eq!(names(&plan.removals), ["pt-app", "pt-lib"]);
            }
            PackageManager::Apk => assert_eq!(
                refusal(stand.plan(&remove("pt-lib"))),
                (PackageReason::Needed, vec!["pt-app".to_string()])
            ),
        }
        let ssh = "openssh-server";
        assert_eq!(
            refusal(stand.plan(&remove(ssh))),
            (PackageReason::Protected, vec![ssh.to_string()])
        );
        let held = PackageChange::Upgrade {
            name: "pt-held".to_string(),
        };
        assert_eq!(refusal(stand.plan(&held)).0, PackageReason::Held);
        // Удалить удержанный пакет APT отказался бы уже после согласия.
        if stand.manager == PackageManager::Apt {
            assert_eq!(
                refusal(stand.plan(&remove("pt-held"))),
                (PackageReason::Held, vec!["pt-held".to_string()])
            );
        }
        assert_eq!(
            refusal(stand.plan(&install("no-such"))).0,
            PackageReason::NotFound
        );
        assert_eq!(
            refusal(stand.plan(&install("pt-app-"))).0,
            PackageReason::NotFound
        );
        let mut plan = stand.plan(&install("pt-c++")).unwrap();
        plan.lines.push("Remv everything".to_string());
        assert_eq!(
            refusal(stand.run(&install("pt-c++"), &plan, None)).0,
            PackageReason::Changed
        );
        assert_eq!(stand.state().packages, before);
    });
    // Без root план строится, а изменение отклонено до начала.
    // Сервер готовится заново: между двумя очередями его мог занять другой тест.
    let stand = Stand::alpine();
    let live = &stand.live;
    let plain = live.trusted_server_as(2224, "cshuser").id;
    let plan = plan(&ServerCall::new(&live.store, &plain), &install("pt-c++")).unwrap();
    let refused = change(
        &ServerCall::new(&live.store, &plain),
        &install("pt-c++"),
        &plan.lines,
    );
    assert_eq!(refusal(refused).0, PackageReason::NeedsRoot);
}

/// Пакет, который не настраивается, назван; посторонний сломанный не портит
/// чужой исход; работа доводится до конца.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_broken_package_is_told_from_the_rest() {
    on_both(|stand| {
        let PackageOutcome::Partly {
            remaining, detail, ..
        } = stand.agree(&install("pt-bad")).unwrap()
        else {
            panic!("the broken package is not noticed");
        };
        assert_eq!(remaining, ["pt-bad"]);
        assert!(detail.contains("cannot start"), "{detail}");
        assert_eq!(stand.state().unfinished, ["pt-bad"]);
        assert!(is_done(&stand.agree(&install("pt-c++")).unwrap()));
        assert_eq!(stand.state().unfinished, ["pt-bad"]);
        if stand.manager == PackageManager::Apt {
            assert!(matches!(
                stand.agree(&PackageChange::Finish).unwrap(),
                PackageOutcome::Partly { .. }
            ));
            stand.sh("touch /etc/pt-allow");
        } else {
            // apk ставит пакет заново той же версии, а его сценарий не повторяет.
            let plan = stand.plan(&PackageChange::Finish).unwrap();
            assert_eq!(names(&plan.upgrades), ["pt-bad"]);
            assert_eq!(plan.upgrades[0].from, plan.upgrades[0].to);
        }
        assert!(is_done(&stand.agree(&PackageChange::Finish).unwrap()));
        assert!(stand.state().unfinished.is_empty());
    });
}

/// Обрыв соединения посреди установки: сервер продолжает, исход узнаётся
/// позже, сценарий пакета выполнен ровно один раз.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_lost_connection_does_not_lose_the_outcome() {
    on_both(|stand| {
        let slow = install("pt-slow");
        let plan = stand.plan(&slow).unwrap();
        let outcome = std::thread::scope(|scope| {
            let running = scope.spawn(|| stand.run(&slow, &plan, None));
            stand.wait_for_slow();
            assert_eq!(stand.sh(CUT), "cut");
            running.join().unwrap()
        });
        assert_eq!(outcome.unwrap(), PackageOutcome::Continues);
        let check = || {
            check(
                &ServerCall::new(&stand.live.store, &stand.user),
                &slow,
                &plan,
            )
            .unwrap()
        };
        assert_eq!(check(), PackageOutcome::Continues);
        // Пока идёт эта установка, другая не начинается.
        assert_eq!(
            refusal(stand.plan(&install("pt-c++"))).0,
            PackageReason::Busy
        );
        stand.wait();
        assert_eq!(check(), PackageOutcome::Done { new_settings: None });
        assert_eq!(
            stand.sh("tr '\\n' ' ' < /var/log/pt-slow"),
            "1 2 3 4 5 6 7 8 finished"
        );
    });
}

/// Отмена до начала ничего не меняет, отмена посреди установки прекращает
/// только ожидание.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_cancelled_change_is_told_honestly() {
    on_both(|stand| {
        let slow = install("pt-slow");
        let plan = stand.plan(&slow).unwrap();
        let name = |step: &str| format!("packages-{step}-{:?}", stand.manager);
        cancel_operation(&name("early"));
        assert_eq!(
            stand.run(&slow, &plan, Some(&name("early"))),
            Err(AppError::CANCELLED)
        );
        assert_eq!(stand.version("pt-slow"), None);

        let outcome = std::thread::scope(|scope| {
            let running = scope.spawn(|| stand.run(&slow, &plan, Some(&name("late"))));
            stand.wait_for_slow();
            cancel_operation(&name("late"));
            running.join().unwrap()
        });
        assert_eq!(outcome.unwrap(), PackageOutcome::Continues);
        stand.wait();
        assert_eq!(stand.version("pt-slow").as_deref(), Some("1.0"));
        // Соединение после отмены пригодно для следующего изменения.
        assert!(is_done(&stand.agree(&install("pt-c++")).unwrap()));
    });
}

/// Отмена сразу после согласия, пока скрипт ещё сверяет план: исход тот, что
/// на сервере, а не «ничего не сделано».
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_change_cancelled_at_the_very_start_is_followed() {
    on_both(|stand| {
        for step in 0..6u64 {
            let wanted = install("pt-c++");
            let plan = stand.plan(&wanted).unwrap();
            let name = format!("packages-start-{step}-{:?}", stand.manager);
            let result = std::thread::scope(|scope| {
                let running = scope.spawn(|| stand.run(&wanted, &plan, Some(&name)));
                std::thread::sleep(Duration::from_millis(500 * step));
                cancel_operation(&name);
                running.join().unwrap()
            });
            stand.wait();
            let present = stand.version("pt-c++").is_some();
            match result {
                Err(error) => {
                    assert!(error.is_cancelled());
                    assert!(!present, "step {step}");
                }
                Ok(PackageOutcome::Done { .. }) => assert!(present, "step {step}"),
                Ok(PackageOutcome::Continues) => {}
                Ok(other) => panic!("step {step}: {other:?}"),
            }
            if present {
                assert!(is_done(&stand.agree(&remove("pt-c++")).unwrap()));
            }
        }
    });
}

/// Убитый посередине dpkg: приложение это видит и доводит работу до конца.
/// Недоступный репозиторий не выдаётся за полный успех.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_an_interrupted_dpkg_is_finished() {
    let stand = Stand::debian();
    stand.sh("(apt-get -y install pt-slow >/dev/null 2>&1 &) ; true");
    stand.wait_for_slow();
    assert_eq!(
        stand.state().work,
        PackageWork::Busy {
            program: Some("apt-get".to_string())
        }
    );
    stand.sh("pkill -9 apt-get; pkill -9 dpkg; pkill -9 -f 'pt-slow.postins[t]'; sleep 1");
    let state = stand.state();
    assert!(state.interrupted);
    assert_eq!(state.unfinished, ["pt-slow"]);
    assert_eq!(
        refusal(stand.plan(&install("pt-c++"))),
        (PackageReason::Interrupted, vec!["pt-slow".to_string()])
    );
    assert!(is_done(&stand.agree(&PackageChange::Finish).unwrap()));
    let state = stand.state();
    assert!(!state.interrupted && state.unfinished.is_empty());

    stand.sh("echo 'deb [trusted=yes] http://127.0.0.1:9/debian x main' > /etc/apt/sources.list.d/dead.list");
    let partial = refresh(&ServerCall::new(&stand.live.store, &stand.user)).unwrap();
    assert!(!partial.complete);
    assert!(partial.detail.contains("127.0.0.1:9"), "{}", partial.detail);
    stand.sh("rm /etc/apt/sources.list.d/dead.list; apt-get update");
}
