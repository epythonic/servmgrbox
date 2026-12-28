//! Автоматические обновления APT: работают ли они на самом деле и как их включить
//! и выключить.
//!
//! «Включено» в одном файле ещё ничего не значит: программу могли удалить,
//! следующий файл мог выключить её обратно, расписание — не работать, а источник
//! исправлений мог не попасть в разрешённые (`allowed.rs`). Поэтому состояние
//! складывается из действующих значений и расписания, а после записи читается
//! заново.

use super::allowed;
use crate::app_error::Refusal;
use crate::models::ServerProfile;
use crate::package_manager;
use crate::package_manager::PackageManager;
use crate::remote_write::{
    read_optional, replace_as_root, sha256_hex, write_failure, Expected, ReplaceOutcome,
};
use crate::script_output::{new_mark, sections};
use crate::security::{AutoProblem, AutoUpdates, AutoUpdatesOutcome};
use crate::security_failure::{SecurityFailure, SecurityReason};
use crate::server_path::ServerPath;
use crate::ssh::Limits;
use crate::ssh::SshClient;
use crate::storage::Store;
use crate::sudo::root_gap;
use crate::AppError;
use std::collections::HashMap;

/// Чтение настроек и расписания; стоит перед скриптом с функцией `part`. Скрипты
/// проверяют сценарии в `scripts/packages/`.
pub(super) const SCRIPT: &str = include_str!("../scripts/auto_updates.sh");
const STATE_SCRIPT: &str = include_str!("../scripts/auto_updates_state.sh");
const OWNER_SCRIPT: &str = include_str!("../scripts/auto_updates_owner.sh");
/// Предел вывода: десяток строк.
const OUTPUT_LIMIT: usize = 256 * 1024;
/// Файл, который пишет и сама программа при установке.
const SETTINGS_PATH: &str = "/etc/apt/apt.conf.d/20auto-upgrades";
/// Файл настроек больше этого — не то, что здесь ожидают.
const SETTINGS_LIMIT: usize = 256 * 1024;

/// Общий выключатель расписания APT; незаданный — включён.
const PERIODIC: &str = "APT::Periodic::Enable";
/// Раз в сколько дней обновлять списки; незаданное — никогда.
const LISTS: &str = "APT::Periodic::Update-Package-Lists";
/// Раз в сколько дней ставить обновления; незаданное — никогда.
const UPGRADE: &str = "APT::Periodic::Unattended-Upgrade";
/// Перезагружать ли сервер, если обновления этого просят, и в какое время.
const REBOOT: &str = "Unattended-Upgrade::Automatic-Reboot";
const REBOOT_TIME: &str = "Unattended-Upgrade::Automatic-Reboot-Time";

/// Действующие значения настроек.
struct Settings<'a>(HashMap<&'a str, &'a str>);

impl<'a> Settings<'a> {
    /// Читает строки «ИМЯ=ЗНАЧЕНИЕ».
    fn of(lines: &[&'a str]) -> Self {
        Self(
            lines
                .iter()
                .filter_map(|line| line.split_once('='))
                .collect(),
        )
    }

    /// Включено ли значение. У выключателя незаданное значит «да», у сроков —
    /// «нет».
    fn is_on(&self, name: &str) -> bool {
        self.0
            .get(name)
            .map_or(name == PERIODIC, |value| value.trim() != "0")
    }
}

/// Работает ли расписание и что ему мешает, по строкам части `auto-timer`.
fn schedule_problems(lines: &[&str]) -> Vec<AutoProblem> {
    match lines.first().copied() {
        Some("cron yes") => Vec::new(),
        Some("cron no") => vec![AutoProblem::CronStopped],
        Some("cron missing") | None => vec![AutoProblem::ScheduleMissing],
        Some(_) => lines
            .iter()
            .filter_map(|line| {
                let mut words = line.split(' ');
                let name = words.next()?;
                // Таймер, который идёт сейчас, но выключен, пропадёт после
                // перезагрузки: это тоже не работающее расписание.
                let runs = words.next() == Some("active");
                let stays = matches!(words.next(), Some("enabled" | "static"));
                (!runs || !stays).then(|| AutoProblem::TimerOff {
                    name: name.to_string(),
                })
            })
            .collect(),
    }
}

/// Складывает ответ сервера в состояние.
pub(super) fn judge(parts: &HashMap<&str, Vec<&str>>) -> AutoUpdates {
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let settings = Settings::of(lines("auto-settings"));
    let installed = parts.contains_key("auto-program");
    let mut problems = Vec::new();
    if !installed {
        problems.push(AutoProblem::ProgramMissing);
    }
    if !settings.is_on(UPGRADE) {
        problems.push(AutoProblem::SwitchedOff);
    }
    if !settings.is_on(PERIODIC) {
        problems.push(AutoProblem::PeriodicOff);
    }
    if !settings.is_on(LISTS) {
        problems.push(AutoProblem::ListsOff);
    }
    problems.extend(schedule_problems(lines("auto-timer")));
    let limits = allowed::read(parts);
    if limits.no_source {
        problems.push(AutoProblem::NoSource);
    }
    if limits.all_excluded {
        problems.push(AutoProblem::SourcesExcluded);
    }
    let value = |name: &str| settings.0.get(name).map(|value| value.trim());
    let reboots = value(REBOOT).is_some_and(|word| {
        // Слова, которые APT считает согласием.
        ["true", "yes", "on", "with", "enable", "1"]
            .iter()
            .any(|yes| word.eq_ignore_ascii_case(yes))
    });
    AutoUpdates {
        installed,
        switched_on: settings.is_on(UPGRADE) && settings.is_on(PERIODIC),
        problems,
        last_run_at: lines("auto-last-run")
            .first()
            .and_then(|time| time.trim().parse().ok()),
        reboots,
        reboot_time: value(REBOOT_TIME)
            .filter(|time| reboots && !time.is_empty())
            .map(str::to_string),
        skipped_sources: limits.sources,
        skipped_packages: limits.skipped,
        only_packages: limits.only,
    }
}

/// Читает состояние отдельно от остального. Отказ, если на сервере не APT.
fn read(client: &mut SshClient) -> Result<AutoUpdates, AppError> {
    let mark = new_mark();
    let script = [package_manager::COMMON_SCRIPT, SCRIPT, STATE_SCRIPT].join("\n");
    let output = client.read_script(&script, &[&mark], Limits::of_output(OUTPUT_LIMIT))?;
    let parts = sections(&output, &mark);
    let word = parts
        .get("manager")
        .and_then(|lines| lines.first())
        .copied()
        .unwrap_or_default();
    if package_manager::supported(word) != Some(PackageManager::Apt) {
        return Err(SecurityFailure::new(SecurityReason::Unsupported, word).into());
    }
    Ok(judge(&parts))
}

/// Какие настройки нужно записать, чтобы получить желаемое. То, что уже
/// действует, не трогается: срок «раз в неделю» остаётся сроком администратора.
fn changes(auto: &AutoUpdates, enabled: bool) -> Vec<(&'static str, &'static str)> {
    if !enabled {
        return vec![(UPGRADE, "0")];
    }
    [
        (AutoProblem::PeriodicOff, PERIODIC),
        (AutoProblem::ListsOff, LISTS),
        (AutoProblem::SwitchedOff, UPGRADE),
    ]
    .into_iter()
    .filter(|(problem, _)| auto.problems.contains(problem))
    .map(|(_, name)| (name, "1"))
    .collect()
}

/// Ставит значения в тексте файла настроек. Прочие строки и слова после значения
/// остаются прежними; чего в файле нет, дописывается в конец: у APT действует
/// последнее значение.
fn with_values(text: &str, values: &[(&str, &str)]) -> String {
    /// Конец строки после `ИМЯ "значение"`, если строка задаёт это имя.
    fn rest_of<'a>(line: &'a str, name: &str) -> Option<&'a str> {
        let line = line.trim_start();
        let head = line.get(..name.len())?;
        let rest = line[name.len()..].trim_start().strip_prefix('"')?;
        head.eq_ignore_ascii_case(name)
            .then(|| rest.split_once('"'))?
            .map(|(_, rest)| rest)
    }
    let mut changed = String::with_capacity(text.len() + 128);
    let mut met = vec![false; values.len()];
    for line in text.split_inclusive('\n') {
        let found = values
            .iter()
            .enumerate()
            .find_map(|(at, (name, value))| Some((at, *name, *value, rest_of(line, name)?)));
        match found {
            Some((at, name, value, rest)) => {
                met[at] = true;
                changed.push_str(&format!("{name} \"{value}\"{rest}"));
            }
            None => changed.push_str(line),
        }
    }
    for ((name, value), met) in values.iter().zip(met) {
        if !met {
            if !changed.is_empty() && !changed.ends_with('\n') {
                changed.push('\n');
            }
            changed.push_str(&format!("{name} \"{value}\";\n"));
        }
    }
    changed
}

/// Какой файл определяет первую из настроек, которая не стала желаемой. `None` —
/// все стали или файл узнать не удалось.
fn overriding(client: &mut SshClient, auto: &AutoUpdates, enabled: bool) -> Option<String> {
    let name = if enabled {
        changes(auto, true).last()?.0
    } else if auto.switched_on {
        UPGRADE
    } else {
        return None;
    };
    let owner = client
        .read_script(OWNER_SCRIPT, &[name], Limits::of_output(OUTPUT_LIMIT))
        .ok()?;
    owner
        .lines()
        .next()
        .map(str::to_string)
        .filter(|path| !path.is_empty())
}

/// Включает или выключает обновления: правит свой файл, читает состояние снова и,
/// если оно не то, называет файл, который мешает.
pub(super) fn set(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    enabled: bool,
) -> Result<AutoUpdatesOutcome, AppError> {
    let refuse = |reason, detail: &str| Err(SecurityFailure::new(reason, detail).into());
    if let Some(gap) = root_gap(client, profile, store)? {
        return Err(SecurityFailure::from_gap(gap).into());
    }
    let before = read(client)?;
    if enabled && !before.installed {
        return refuse(SecurityReason::ProgramMissing, "");
    }
    let path = &ServerPath::new(SETTINGS_PATH);
    let old = match read_optional(client, path, SETTINGS_LIMIT)? {
        Some(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Some(text),
            Err(_) => {
                return refuse(
                    SecurityReason::Failed,
                    "The settings file is not UTF-8 text",
                )
            }
        },
        None => None,
    };
    let text = with_values(
        old.as_deref().unwrap_or_default(),
        &changes(&before, enabled),
    );
    if Some(&text) != old.as_ref() && !(text.is_empty() && old.is_none()) {
        let expected = match &old {
            Some(old) => Expected::Sha256(sha256_hex(old.as_bytes())),
            None => Expected::Absent,
        };
        client.check_cancelled()?;
        // Дальше ответ «отменено» был бы неправдой: файл уже меняется.
        client.mark_committed();
        client.clear_cancellation();
        let written = replace_as_root(client, profile, store, path, &expected, text.as_bytes())?;
        match written {
            ReplaceOutcome::Written { .. } => {}
            ReplaceOutcome::Changed { .. } | ReplaceOutcome::Exists => {
                return refuse(SecurityReason::Changed, SETTINGS_PATH);
            }
            ReplaceOutcome::Unknown { message } => {
                return Ok(AutoUpdatesOutcome::Unknown { detail: message });
            }
            other => {
                let detail = write_failure(path, &other).unwrap_or_default();
                return refuse(SecurityReason::Failed, &detail);
            }
        }
    }
    match read(client) {
        Ok(auto_updates) => Ok(AutoUpdatesOutcome::Read {
            overridden_by: overriding(client, &auto_updates, enabled),
            auto_updates,
        }),
        // Показывают слова сервера, а не название причины.
        Err(error) => Ok(AutoUpdatesOutcome::Unknown {
            detail: SecurityFailure::of(&error)
                .map_or_else(|| error.to_string(), |failure| failure.detail.clone()),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Состояние по ответу сервера.
    fn state(output: &str) -> AutoUpdates {
        judge(&sections(output, "M"))
    }

    /// Сервер, на котором всё работает.
    const WORKS: &str = "M auto-program\nM auto-settings\nAPT::Periodic::Update-Package-Lists=1\nAPT::Periodic::Unattended-Upgrade=1\nM auto-timer\napt-daily.timer active enabled\napt-daily-upgrade.timer active enabled\nM auto-last-run\n1798195328\n";

    /// «Включено» — только если сошлось всё, а помеха названа.
    #[test]
    fn working_means_that_nothing_is_in_the_way() {
        let works = state(WORKS);
        assert!(works.problems.is_empty() && works.switched_on);
        assert_eq!(works.last_run_at, Some(1_798_195_328));
        for (from, to, problem) in [
            ("M auto-program\n", "", AutoProblem::ProgramMissing),
            (
                "Unattended-Upgrade=1",
                "Unattended-Upgrade=0",
                AutoProblem::SwitchedOff,
            ),
            (
                "M auto-settings\n",
                "M auto-settings\nAPT::Periodic::Enable=0\n",
                AutoProblem::PeriodicOff,
            ),
            (
                "Update-Package-Lists=1",
                "Update-Package-Lists=0",
                AutoProblem::ListsOff,
            ),
            (
                "upgrade.timer active enabled",
                "upgrade.timer active disabled",
                AutoProblem::TimerOff {
                    name: "apt-daily-upgrade.timer".to_string(),
                },
            ),
            (
                "apt-daily.timer active enabled",
                "apt-daily.timer inactive masked",
                AutoProblem::TimerOff {
                    name: "apt-daily.timer".to_string(),
                },
            ),
        ] {
            assert_eq!(state(&WORKS.replace(from, to)).problems, [problem]);
        }
        let empty = state("M auto-settings\nM auto-timer\ncron no\n");
        assert_eq!(
            empty.problems,
            [
                AutoProblem::ProgramMissing,
                AutoProblem::SwitchedOff,
                AutoProblem::ListsOff,
                AutoProblem::CronStopped
            ]
        );
        assert_eq!(
            schedule_problems(&["cron missing"]),
            [AutoProblem::ScheduleMissing]
        );
        assert!(schedule_problems(&["cron yes"]).is_empty());
    }

    /// Программа без разрешённого источника исправлений ничего не ставит.
    #[test]
    fn a_program_without_a_source_installs_nothing() {
        let source = "/f|k|bookworm-security|Debian|oldstable-security|bookworm-security|Debian-Security|main|http://deb.debian.org/x\n";
        let with = |rules: &str, sources: &str| {
            state(&format!(
                "{WORKS}M auto-rules\n{rules}M auto-distro\nDebian\nbookworm\nM auto-sources\n{sources}"
            ))
        };
        let rule = "Unattended-Upgrade::Origins-Pattern::=label=Debian-Security\n";
        assert_eq!(with(rule, source).problems, []);
        let excluded = with("", source);
        assert_eq!(excluded.problems, [AutoProblem::SourcesExcluded]);
        assert_eq!(excluded.skipped_sources, ["bookworm-security"]);
        assert_eq!(with(rule, "").problems, [AutoProblem::NoSource]);
    }

    /// Время перезагрузки называется, только если она включена.
    #[test]
    fn a_reboot_of_its_own_is_told() {
        let with = |lines: &str| {
            state(&WORKS.replace("M auto-settings\n", &format!("M auto-settings\n{lines}")))
        };
        let on = with("Unattended-Upgrade::Automatic-Reboot=True\nUnattended-Upgrade::Automatic-Reboot-Time=02:00\n");
        assert_eq!(
            (on.reboots, on.reboot_time.as_deref()),
            (true, Some("02:00"))
        );
        let off = with("Unattended-Upgrade::Automatic-Reboot=false\nUnattended-Upgrade::Automatic-Reboot-Time=02:00\n");
        assert_eq!((off.reboots, off.reboot_time), (false, None));
    }

    /// Меняется только то, что мешает: свой срок администратора остаётся.
    #[test]
    fn only_what_is_off_is_switched_on() {
        let weekly = state(
            &WORKS
                .replace("Unattended-Upgrade=1", "Unattended-Upgrade=7")
                .replace("Update-Package-Lists=1", "Update-Package-Lists=0"),
        );
        assert_eq!(changes(&weekly, true), [(LISTS, "1")]);
        assert_eq!(changes(&weekly, false), [(UPGRADE, "0")]);
        assert!(changes(&state(WORKS), true).is_empty());
    }

    /// Прочие строки, пояснения и отсутствие перевода строки в конце не теряются.
    #[test]
    fn the_rest_of_the_file_stays() {
        let text = "// mine\nAPT::Periodic::Update-Package-Lists \"1\";\n  apt::periodic::unattended-upgrade   \"0\"; // off\nAPT::Periodic::AutocleanInterval \"7\";";
        assert_eq!(
            with_values(text, &[(UPGRADE, "1")]),
            "// mine\nAPT::Periodic::Update-Package-Lists \"1\";\nAPT::Periodic::Unattended-Upgrade \"1\"; // off\nAPT::Periodic::AutocleanInterval \"7\";"
        );
        assert_eq!(
            with_values(text, &[(PERIODIC, "1")]),
            format!("{text}\nAPT::Periodic::Enable \"1\";\n")
        );
        assert_eq!(
            with_values("", &[(LISTS, "1"), (UPGRADE, "1")]),
            "APT::Periodic::Update-Package-Lists \"1\";\nAPT::Periodic::Unattended-Upgrade \"1\";\n"
        );
        // Пояснение и имя подлиннее — не эта настройка.
        let near = "//APT::Periodic::Enable \"0\";\nAPT::Periodic::Enabled \"0\";\n#ж\n";
        assert!(with_values(near, &[(PERIODIC, "1")]).starts_with(near));
    }
}
