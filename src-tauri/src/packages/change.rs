//! Изменение пакетов и его исход.
//!
//! Менеджер, которого запустили по SSH, дорабатывает до конца и после обрыва
//! соединения, и после отмены: останавливать его на середине нельзя. Поэтому
//! потерянный ответ — не неудача, а повод подключиться снова и посмотреть. Код
//! менеджера об исходе говорит мало: из-за одного сломанного пакета он
//! отвечает ошибкой на любую удачную установку. Исход — это состояние
//! пакетов, сверенное с планом.

use super::read::{script, state};
use super::{change_words, plan};
use crate::models::{
    ListsRefresh, PackageChange, PackageOutcome, PackagePlan, PackageState, PackageWork,
    ServerProfile,
};
use crate::package_failure::{PackageFailure, PackageReason};
use crate::script_output::{new_mark, sections};
use crate::ssh::{
    command_error, ensure_not_cancelled, error_text, sanitize_remote_message, SshClient,
    OPERATION_CANCELLED,
};
use crate::storage::Store;
use crate::sudo::{await_root_script_with_data, root_gap};
use std::time::Duration;

/// Скрипты изменения; те же файлы проверяют сценарии в `scripts/packages/`.
const CHANGE_SCRIPT: &str = include_str!("../scripts/package_change.sh");
const REFRESH_SCRIPT: &str = include_str!("../scripts/package_refresh.sh");
/// Сколько раз подключаться после потерянного ответа и сколько ждать между
/// попытками.
const RECONNECT_TRIES: u32 = 3;
const RECONNECT_PAUSE: Duration = Duration::from_secs(5);
/// Сколько раз смотреть на состояние, пока менеджер ещё не взял замок: перед
/// работой скрипт строит план заново, а это секунды.
const LOOKS: u32 = 6;
const LOOK_PAUSE: Duration = Duration::from_secs(2);
/// Сколько последних строк ответа менеджера показывать.
const TOLD_LINES: usize = 20;

/// Сервер, на котором меняются пакеты.
pub(super) struct Server<'a> {
    pub client: &'a mut SshClient,
    pub profile: &'a ServerProfile,
    pub store: &'a Store,
}

impl Server<'_> {
    /// Отказывает, если root недоступен. Ничего не меняет.
    fn require_root(&mut self) -> Result<(), String> {
        match root_gap(self.client, self.profile, self.store)? {
            Some(gap) => Err(PackageFailure::from_gap(gap).into_error()),
            None => Ok(()),
        }
    }

    /// Запускает скрипт от root; отмена прекращает ожидание, но не скрипт.
    fn run(&mut self, body: &str, arguments: &[&str], data: &str) -> Result<Answer, String> {
        let output = await_root_script_with_data(
            self.client,
            self.profile,
            self.store,
            &script(body),
            arguments,
            data.as_bytes(),
        )?;
        Ok(Answer {
            refused: output.exit_code == 12,
            complete: output.exit_code == 0,
            output,
        })
    }
}

/// Ответ изменяющего скрипта.
struct Answer {
    /// Скрипт отказал, ничего не изменив.
    refused: bool,
    complete: bool,
    output: crate::ssh::ExecOutput,
}

/// Последние строки ответа менеджера. Ход работы он перерисовывает в одной
/// строке через `\r`; остаётся её последний вид.
fn told(output: &str) -> String {
    let lines: Vec<&str> = output
        .lines()
        .map(|line| {
            line.trim_end_matches('\r')
                .rsplit('\r')
                .next()
                .unwrap_or(line)
        })
        .filter(|line| !line.trim().is_empty())
        .collect();
    sanitize_remote_message(&lines[lines.len().saturating_sub(TOLD_LINES)..].join("\n"))
}

/// Что из плана не сделано: имена пакетов, которых нет, которые остались на
/// прежней версии, не удалены или не настроены.
fn remaining(plan: &PackagePlan, change: &PackageChange, state: &PackageState) -> Vec<String> {
    let version = |name: &str| {
        state
            .packages
            .iter()
            .find(|package| package.name == name)
            .map(|package| package.version.as_str())
    };
    let unfinished = |name: &String| state.unfinished.contains(name);
    let mut left: Vec<String> = Vec::new();
    for package in &plan.installs {
        if version(&package.name).is_none() || unfinished(&package.name) {
            left.push(package.name.clone());
        }
    }
    for package in &plan.upgrades {
        // Сверяется уход со старой версии, а не точная новая: за время работы
        // в репозитории могла появиться ещё одна. У переустановки версия и
        // должна остаться прежней.
        let now = version(&package.name);
        let same = package.from != package.to && now == package.from.as_deref();
        if now.is_none() || same || unfinished(&package.name) {
            left.push(package.name.clone());
        }
    }
    for package in &plan.removals {
        if version(&package.name).is_some() {
            left.push(package.name.clone());
        }
    }
    if *change == PackageChange::Finish {
        for name in &state.unfinished {
            if !left.contains(name) {
                left.push(name.clone());
            }
        }
    }
    left
}

/// Исход по состоянию, прочитанному после работы.
fn judge(
    plan: &PackagePlan,
    change: &PackageChange,
    state: &PackageState,
    detail: String,
    new_settings: Option<Vec<String>>,
) -> PackageOutcome {
    let remaining = remaining(plan, change, state);
    let unfinished = *change == PackageChange::Finish && state.interrupted;
    if remaining.is_empty() && !unfinished {
        PackageOutcome::Done { new_settings }
    } else {
        PackageOutcome::Partly {
            remaining,
            detail,
            new_settings,
        }
    }
}

/// Подключается заново после потерянного ответа.
fn reconnect(server: &Server) -> Result<SshClient, String> {
    let mut attempt = 1;
    loop {
        match SshClient::connect_with_cancellation(server.profile, None, server.store) {
            Ok(client) => return Ok(client),
            Err(error) if attempt == RECONNECT_TRIES => return Err(error),
            Err(_) => std::thread::sleep(RECONNECT_PAUSE),
        }
        attempt += 1;
    }
}

/// Узнаёт исход, когда ответа нет: соединение оборвалось, менеджер слишком
/// долго молчал или пользователь перестал ждать.
fn settle(
    server: &Server,
    plan: &PackagePlan,
    change: &PackageChange,
    reason: &str,
) -> PackageOutcome {
    let unknown = |error: &str| PackageOutcome::Unknown {
        detail: error_text(error),
    };
    let mut fresh = match reconnect(server) {
        Ok(client) => client,
        Err(error) => return unknown(&error),
    };
    let mut look = 1;
    let outcome = loop {
        let state = match state(&mut fresh) {
            Ok(state) => state,
            Err(error) => break unknown(&error),
        };
        if matches!(state.work, PackageWork::Busy { .. }) {
            break PackageOutcome::Continues;
        }
        // «Отменено» — слово приложения, а не сервера: показывать его незачем.
        let detail = if reason == OPERATION_CANCELLED {
            String::new()
        } else {
            error_text(reason)
        };
        let outcome = judge(plan, change, &state, detail, None);
        if matches!(outcome, PackageOutcome::Done { .. }) {
            break outcome;
        }
        if look == LOOKS {
            break if state.work == PackageWork::Unknown {
                unknown(reason)
            } else {
                outcome
            };
        }
        look += 1;
        std::thread::sleep(LOOK_PAUSE);
    };
    let _ = fresh.disconnect();
    outcome
}

/// Выполняет изменение, если план сервера тот же, что видел пользователь
/// (`shown` — его строки).
pub(super) fn run(
    server: &mut Server,
    change: &PackageChange,
    shown: &[String],
) -> Result<PackageOutcome, String> {
    server.require_root()?;
    let plan = plan::build(server.client, change)?;
    let (kind, name) = change_words(change);
    if plan.lines != shown {
        return Err(
            PackageFailure::of(PackageReason::Changed, name.unwrap_or_default()).into_error(),
        );
    }
    ensure_not_cancelled(server.client.cancellation_token().as_ref())?;
    // Дальше ответ «отменено» был бы неправдой: менеджер уже не остановить.
    server.client.mark_committed();
    let mark = new_mark();
    let arguments: Vec<&str> = [mark.as_str(), kind].into_iter().chain(name).collect();
    let answer = server.run(CHANGE_SCRIPT, &arguments, &plan.lines.join("\n"));
    server.client.clear_cancellation();
    let answer = match answer {
        Ok(answer) => answer,
        Err(reason) => return Ok(settle(server, &plan, change, &reason)),
    };
    if answer.refused {
        return Err(PackageFailure::from_script(&answer.output).into_error());
    }
    let stdout = &answer.output.stdout;
    let parts = sections(stdout, &mark);
    let new_settings = parts.get("settings").map(|lines| {
        lines
            .iter()
            .filter(|line| !line.is_empty())
            .map(ToString::to_string)
            .collect()
    });
    let answered = stdout
        .split(&format!("\n{mark} "))
        .next()
        .unwrap_or_default();
    // Без кода менеджера скрипт до конца не дошёл: например, sudo отказал
    // именно этой команде. Причина тогда не в ответе менеджера.
    let detail = if parts.contains_key("code") {
        told(answered)
    } else {
        command_error(&answer.output)
    };
    match state(server.client) {
        // Замок держит уже не наша работа: она закончилась, раз есть ответ.
        Ok(state) => Ok(judge(&plan, change, &state, detail, new_settings)),
        Err(error) => Ok(PackageOutcome::Unknown {
            detail: error_text(&error),
        }),
    }
}

/// Исход изменения, которого приложение не дождалось. Только читает.
pub(super) fn check(
    client: &mut SshClient,
    change: &PackageChange,
    plan: &PackagePlan,
) -> Result<PackageOutcome, String> {
    Ok(settled(plan, change, &state(client)?))
}

/// Исход по состоянию, когда ответа менеджера не было и не будет.
fn settled(plan: &PackagePlan, change: &PackageChange, state: &PackageState) -> PackageOutcome {
    if matches!(state.work, PackageWork::Busy { .. }) {
        return PackageOutcome::Continues;
    }
    let outcome = judge(plan, change, state, String::new(), None);
    // Не видно, работает ли ещё менеджер: недоделанное может быть в работе.
    if state.work == PackageWork::Unknown && !matches!(outcome, PackageOutcome::Done { .. }) {
        return PackageOutcome::Unknown {
            detail: String::new(),
        };
    }
    outcome
}

/// Обновляет списки репозиториев. Пакеты не меняются.
pub(super) fn refresh(server: &mut Server) -> Result<ListsRefresh, String> {
    server.require_root()?;
    // Чужой и отсутствующий менеджер должен быть назван, а не принят за сбой.
    let work = state(server.client)?.work;
    if let PackageWork::Busy { program } = work {
        let names = program.into_iter().collect();
        return Err(PackageFailure::about(PackageReason::Busy, names, "").into_error());
    }
    let answer = server.run(REFRESH_SCRIPT, &[], "")?;
    if answer.refused {
        return Err(PackageFailure::from_script(&answer.output).into_error());
    }
    let detail = if answer.complete {
        String::new()
    } else {
        let warnings = told(&answer.output.stderr);
        if warnings.is_empty() {
            command_error(&answer.output)
        } else {
            warnings
        }
    };
    Ok(ListsRefresh {
        complete: answer.complete,
        detail,
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::{package, state_with};
    use super::*;
    use crate::models::{PackageManager, PlannedPackage};

    /// Пакет плана.
    fn planned(name: &str, from: Option<&str>, to: Option<&str>) -> PlannedPackage {
        PlannedPackage {
            name: name.to_string(),
            from: from.map(str::to_string),
            to: to.map(str::to_string),
            security: None,
        }
    }

    /// План: новый, обновляемый и удаляемый пакеты.
    fn plan() -> PackagePlan {
        PackagePlan {
            installs: vec![planned("new", None, Some("1"))],
            upgrades: vec![planned("lib", Some("1"), Some("2"))],
            removals: vec![planned("old", Some("1"), None)],
            ..PackagePlan::default()
        }
    }

    /// Всё сделано, даже если посторонний пакет сломан, а версия новее
    /// обещанной.
    #[test]
    fn a_foreign_broken_package_does_not_spoil_the_outcome() {
        let mut state = state_with(
            PackageManager::Apt,
            vec![
                package("new", "1", None, false),
                package("lib", "3", None, false),
                package("broken", "1", None, false),
            ],
        );
        state.unfinished = vec!["broken".to_string()];
        let outcome = judge(
            &plan(),
            &PackageChange::UpgradeAll,
            &state,
            "E: broken".to_string(),
            Some(Vec::new()),
        );
        assert_eq!(
            outcome,
            PackageOutcome::Done {
                new_settings: Some(Vec::new())
            }
        );
        // Но довести работу до конца, пока он сломан, не удалось.
        let left = remaining(&PackagePlan::default(), &PackageChange::Finish, &state);
        assert_eq!(left, ["broken"]);
    }

    /// Каждое невыполненное обещание названо.
    #[test]
    fn what_is_not_done_is_named() {
        let mut state = state_with(
            PackageManager::Apt,
            vec![
                package("lib", "1", None, false),
                package("old", "1", None, false),
            ],
        );
        let all = PackageChange::UpgradeAll;
        assert_eq!(remaining(&plan(), &all, &state), ["new", "lib", "old"]);
        state.packages[0].version = "2".to_string();
        state.unfinished = vec!["lib".to_string()];
        assert_eq!(remaining(&plan(), &all, &state), ["new", "lib", "old"]);
    }

    /// Переустановка оставляет версию прежней, и это не провал; провал видно
    /// по состоянию пакета.
    #[test]
    fn a_reinstalled_package_keeps_its_version() {
        let plan = PackagePlan {
            upgrades: vec![planned("lib", Some("1"), Some("1"))],
            ..PackagePlan::default()
        };
        let mut state = state_with(PackageManager::Apk, vec![package("lib", "1", None, false)]);
        assert!(remaining(&plan, &PackageChange::Finish, &state).is_empty());
        state.unfinished = vec!["lib".to_string()];
        assert_eq!(remaining(&plan, &PackageChange::Finish, &state), ["lib"]);
    }

    /// Пока не видно, работает ли менеджер, недоделанное не названо провалом,
    /// а ненастроенное — успехом.
    #[test]
    fn an_unseen_manager_is_not_judged() {
        let install = PackageChange::Install {
            name: "new".to_string(),
        };
        let plan = PackagePlan {
            installs: vec![planned("new", None, Some("1"))],
            ..PackagePlan::default()
        };
        let mut state = state_with(PackageManager::Apt, Vec::new());
        assert!(matches!(
            settled(&plan, &install, &state),
            PackageOutcome::Partly { .. }
        ));
        state.work = PackageWork::Unknown;
        assert!(matches!(
            settled(&plan, &install, &state),
            PackageOutcome::Unknown { .. }
        ));
        state.packages = vec![package("new", "1", None, false)];
        state.unfinished = vec!["new".to_string()];
        assert!(matches!(
            settled(&plan, &install, &state),
            PackageOutcome::Unknown { .. }
        ));
        state.unfinished.clear();
        assert!(matches!(
            settled(&plan, &install, &state),
            PackageOutcome::Done { .. }
        ));
    }

    /// Оборванный dpkg — не конец работы, даже если все пакеты на месте.
    #[test]
    fn an_interrupted_manager_is_not_finished() {
        let mut state = state_with(PackageManager::Apt, Vec::new());
        state.interrupted = true;
        let outcome = judge(
            &PackagePlan::default(),
            &PackageChange::Finish,
            &state,
            String::new(),
            None,
        );
        assert!(matches!(outcome, PackageOutcome::Partly { .. }));
    }

    /// От строки, которую менеджер перерисовывал, остаётся последний вид.
    #[test]
    fn the_progress_is_cut_from_the_answer() {
        assert_eq!(
            told("(Reading ... 5%\r(Reading ... 100%\r\n\nSetting up x\r\nE: no\n"),
            "(Reading ... 100%\nSetting up x\nE: no"
        );
        let long: String = (0..50).map(|n| format!("line {n}\n")).collect();
        assert_eq!(told(&long).lines().count(), TOLD_LINES);
    }
}
