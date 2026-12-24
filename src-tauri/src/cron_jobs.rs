//! Раздел «Cron»: список задач и изменение crontab подключённого пользователя.

mod crontab;
mod install;
mod listing;
mod system_files;

use crate::cron_failure::{CronFailure, CronReason};
use crate::cron_schedule::{CronKind, CronTiming};
use crate::models::{
    CronAction, CronForecast, CronJob, CronJobInput, CronList, CronOrigin, CronRun,
    CronWriteResult, LegacyCronJob,
};
use crate::script_output::new_mark;
use crate::ssh::with_client;
use crate::storage::Store;
use crontab::{apply, check_schedule, job_line, user_jobs, Change};
use install::{change_user_crontab, read_user_crontab};
use listing::{human_cron, parse_listing, LISTING_LIMIT_BYTES, LISTING_SCRIPT};

/// Список задач: crontab пользователя (можно править) и системные файлы
/// `/etc/crontab` и `/etc/cron.d/*` (только чтение).
///
/// Crontab, который сервер не отдал, списку не мешает: причина стоит рядом с
/// системными задачами. Обрыв связи — ошибка всего чтения.
pub(crate) fn list(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<CronList, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        let (crontab, user_failure) = match read_user_crontab(client) {
            Ok(crontab) => (crontab.unwrap_or_default(), None),
            Err(error) => match CronFailure::parse(&error) {
                Some(failure) => (Vec::new(), Some(failure)),
                None => return Err(error),
            },
        };
        let mark = new_mark();
        let output = client.exec_posix_script_bounded(
            LISTING_SCRIPT,
            &[&mark, "files"],
            LISTING_LIMIT_BYTES,
        )?;
        let server = parse_listing(&output, &mark);
        let mut jobs = user_jobs(&crontab)
            .into_iter()
            .map(|job| {
                let (summary, run) = server.describe(&job.schedule, job.enabled, None, job.zone);
                CronJob {
                    id: job.id,
                    origin: CronOrigin::User,
                    user: profile.username.clone(),
                    schedule: job.schedule,
                    summary,
                    command: job.command,
                    enabled: job.enabled,
                    run,
                }
            })
            .collect::<Vec<_>>();
        jobs.extend(server.listed_system_jobs());
        Ok(CronList {
            clock: server.now.map(|clock| clock.to_rfc3339()),
            program: server.kind,
            daemon: server.daemon,
            jobs,
            user_failure,
            unread: server.unread,
            cut: server.cut,
        })
    })
}

/// Тот же список для прежнего экрана; уходит вместе с ним.
pub(crate) fn legacy_list(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<LegacyCronJob>, String> {
    let list = list(store, server_id, operation_id)?;
    Ok(list
        .jobs
        .into_iter()
        .map(|job| LegacyCronJob {
            editable: job.origin == CronOrigin::User,
            source: match job.origin {
                CronOrigin::User => "User crontab".to_string(),
                CronOrigin::System { path, .. } => path,
            },
            human_schedule: human_cron(&job.schedule),
            next_run: match job.run {
                CronRun::Next { at } => Some(at),
                _ => None,
            },
            id: job.id,
            user: job.user,
            schedule: job.schedule,
            command: job.command,
            enabled: job.enabled,
        })
        .collect())
}

/// Ближайшие запуски расписания, которое пользователь ещё набирает. К серверу
/// не обращается: `program` и `clock` взяты из показанного списка, прочитанного
/// `elapsed` секунд назад.
pub(crate) fn forecast(
    schedule: &str,
    program: CronKind,
    clock: Option<&str>,
    elapsed: u32,
) -> Result<CronForecast, String> {
    let timing = CronTiming::parse(schedule, program)
        .map_err(|error| CronFailure::from(error).into_error())?;
    Ok(listing::forecast(&timing, clock, elapsed))
}

/// Задачу из системного файла здесь не меняют.
fn require_user_job(id: &str) -> Result<(), String> {
    if id.starts_with("user:") {
        Ok(())
    } else {
        Err(CronFailure::new(CronReason::ReadOnly).into_error())
    }
}

/// Добавляет задачу (без `id`) или заменяет существующую (с `id` из списка).
///
/// Меняется только crontab подключённого пользователя. Остальные строки
/// остаются прежними; если задачу или crontab изменили на сервере, ничего не
/// записывается, и ответ говорит об этом.
pub(crate) fn save(
    store: &Store,
    server_id: &str,
    input: &CronJobInput,
    operation_id: Option<&str>,
) -> Result<CronWriteResult, String> {
    if input.command.trim().is_empty() || input.command.contains(['\n', '\r', '\0']) {
        return Err(CronFailure::new(CronReason::Command).into_error());
    }
    if let Some(id) = &input.id {
        require_user_job(id)?;
    }
    let line = job_line(&input.schedule, &input.command, input.enabled);
    with_client(store, server_id, operation_id, |client, _| {
        let mark = new_mark();
        let output =
            client.exec_posix_script_bounded(LISTING_SCRIPT, &[&mark], LISTING_LIMIT_BYTES)?;
        let kind = parse_listing(&output, &mark).kind;
        change_user_crontab(client, &|current| {
            check_schedule(current, input.id.as_deref(), &input.schedule, kind)?;
            let change = match input.id.as_deref() {
                Some(id) => Change::Replace { id, line: &line },
                None => Change::Add { line: &line },
            };
            apply(current, &change)
        })
    })
}

/// Удаляет, включает или отключает задачу пользователя.
pub(crate) fn run_action(
    store: &Store,
    server_id: &str,
    id: &str,
    action: CronAction,
    operation_id: Option<&str>,
) -> Result<CronWriteResult, String> {
    require_user_job(id)?;
    with_client(store, server_id, operation_id, |client, _| {
        change_user_crontab(client, &|current| {
            let change = match action {
                CronAction::Delete => Change::Delete { id },
                CronAction::Enable => Change::Enable { id },
                CronAction::Disable => Change::Disable { id },
            };
            apply(current, &change)
        })
    })
}

/// Сквозные тесты на настоящем sshd; как их запускать, описано в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::cron_schedule::{FieldName, ScheduleHint};
    use crate::models::{CronDaemon, CronSkip, CronSkipReason};
    use crate::remote_write::live_tests::sh;
    use crate::ssh::SshClient;
    use chrono::DateTime;

    /// На сервере: cron работает у пользователя с оболочкой входа tcsh.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_cron_works_for_a_user_whose_login_shell_is_tcsh() {
        let mut client = crate::remote_write::live_tests::connect_as_csh_user();
        assert!(sh(&mut client, "echo $shell").ends_with("tcsh"));
        sh(&mut client, "crontab -r >& /dev/null; true");
        assert_eq!(read_user_crontab(&mut client).unwrap(), None);

        let line = job_line("0 1 * * *", "/backup", true);
        let added = change_user_crontab(&mut client, &|current| {
            apply(current, &Change::Add { line: &line })
        });
        assert_eq!(added.unwrap(), CronWriteResult::Done);
        let crontab = read_user_crontab(&mut client).unwrap().unwrap();
        assert_eq!(crontab, b"0 1 * * * /backup\n");
        assert_eq!(user_jobs(&crontab).len(), 1);
        assert_eq!(sh(&mut client, "ls -A ~ | grep -c servmgrbox; true"), "0");
        sh(&mut client, "crontab -r");
    }

    /// На сервере: crontab меняется, когда в домашний каталог нельзя писать.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_cron_works_when_the_home_directory_cannot_be_written() {
        // Служебный пользователь с домом только для чтения: новый crontab
        // идёт через закрытый каталог в /tmp.
        let mut root = crate::remote_write::live_tests::connect();
        root.exec_ok(
            "deluser --remove-home cronro >/dev/null 2>&1; rm -rf /home/cronro; adduser -D cronro && echo 'cronro:cron-test-1' | chpasswd 2>/dev/null && chown root /home/cronro && chmod 755 /home/cronro",
        )
        .unwrap();
        let mut client = SshClient::connect_for_tests("127.0.0.1:2221", "cronro", "cron-test-1")
            .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up");
        sh(&mut client, "crontab -r 2>/dev/null; true");

        let line = job_line("0 1 * * *", "/backup", true);
        let added = change_user_crontab(&mut client, &|current| {
            apply(current, &Change::Add { line: &line })
        });
        assert_eq!(added.unwrap(), CronWriteResult::Done);
        assert_eq!(
            read_user_crontab(&mut client).unwrap().unwrap(),
            b"0 1 * * * /backup\n"
        );
        assert_eq!(
            sh(&mut root, "ls -A /tmp | grep -c '^.servmgrbox-'; true"),
            "0"
        );
        assert_eq!(
            sh(&mut root, "ls -A /home/cronro | grep -c servmgrbox; true"),
            "0"
        );
        sh(&mut client, "crontab -r");
    }

    /// На сервере: действие с задачей меняет одну строку crontab и ничего больше.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_cron_jobs_change_one_line_and_nothing_else() {
        // Отдельный сервер, чтобы crontab root не пересекался с другими тестами.
        let mut client = SshClient::connect_for_tests("127.0.0.1:2223", "root", "servmgrbox123")
            .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up");
        sh(&mut client, "crontab -r 2>/dev/null; true");
        assert_eq!(read_user_crontab(&mut client).unwrap(), None);

        // Первая задача создаёт crontab.
        let first = job_line("0 1 * * *", "echo \"a   b\"", true);
        change_user_crontab(&mut client, &|current| {
            apply(current, &Change::Add { line: &first })
        })
        .unwrap();
        assert_eq!(sh(&mut client, "crontab -l"), "0 1 * * * echo \"a   b\"");

        // Кто-то вручную добавляет комментарий в CP1251 и вторую задачу.
        sh(&mut client, "{ printf '# \\352\\356\\354\\354\\n'; crontab -l; echo '30 2 * * * /other'; } | crontab -");
        let before = read_user_crontab(&mut client).unwrap().unwrap();
        assert!(before.starts_with(b"# \xEA\xEE\xEC\xEC\n"));

        // Правка расписания первой задачи меняет только её строку.
        let jobs = user_jobs(&before);
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].command, "echo \"a   b\"");
        let edited = job_line("15 3 * * *", &jobs[0].command, true);
        change_user_crontab(&mut client, &|current| {
            apply(
                current,
                &Change::Replace {
                    id: &jobs[0].id,
                    line: &edited,
                },
            )
        })
        .unwrap();
        let after = read_user_crontab(&mut client).unwrap().unwrap();
        assert_eq!(
            after,
            b"# \xEA\xEE\xEC\xEC\n15 3 * * * echo \"a   b\"\n30 2 * * * /other\n"
        );

        // Прежний идентификатор больше ничего не называет: действие останавливается.
        let stale = change_user_crontab(&mut client, &|current| {
            apply(current, &Change::Delete { id: &jobs[0].id })
        });
        assert_eq!(stale.unwrap(), CronWriteResult::Gone);
        assert_eq!(read_user_crontab(&mut client).unwrap().unwrap(), after);

        // Отключение и удаление второй задачи.
        let other = user_jobs(&after)[1].id.clone();
        change_user_crontab(&mut client, &|current| {
            apply(current, &Change::Disable { id: &other })
        })
        .unwrap();
        let disabled = read_user_crontab(&mut client).unwrap().unwrap();
        assert!(disabled.ends_with(b"# SERVMGRBOX_DISABLED 30 2 * * * /other\n"));
        let other = user_jobs(&disabled)[1].id.clone();
        change_user_crontab(&mut client, &|current| {
            apply(current, &Change::Delete { id: &other })
        })
        .unwrap();
        assert_eq!(
            read_user_crontab(&mut client).unwrap().unwrap(),
            b"# \xEA\xEE\xEC\xEC\n15 3 * * * echo \"a   b\"\n"
        );
        assert_eq!(sh(&mut client, "ls -A ~ | grep -c servmgrbox || true"), "0");
        sh(&mut client, "crontab -r");
    }

    /// Воскресенье как `0` записывается, а прогноз — воскресная полночь по
    /// часам сервера: они идут по UTC+5:30.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_sunday_job_is_saved_and_forecast_by_the_server_clock() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let mut root = crate::sudo::live_tests::root_client();
        sh(&mut root, "crontab -r 2>/dev/null; true");
        let live = crate::ssh::live_tests::Live::new();
        let server = live.trusted_server(2224);
        let input = |id: Option<String>, schedule: &str, command: &str| CronJobInput {
            id,
            schedule: schedule.to_string(),
            command: command.to_string(),
            enabled: true,
        };
        let save = |input: &CronJobInput| super::save(&live.store, &server.id, input, None);
        let refusal = |input: &CronJobInput| CronFailure::parse(&save(input).unwrap_err()).unwrap();
        let act = |id: &str, action| run_action(&live.store, &server.id, id, action, None);
        let list = || {
            list(&live.store, &server.id, None)
                .unwrap()
                .jobs
                .into_iter()
                .find(|job| job.origin == CronOrigin::User)
                .unwrap()
        };

        assert_eq!(
            save(&input(None, "0 0 * * 0", "/weekly")),
            Ok(CronWriteResult::Done)
        );
        assert_eq!(sh(&mut root, "crontab -l"), "0 0 * * 0 /weekly");
        let CronRun::Next { at } = list().run else {
            panic!("the job has no next run");
        };
        let run = DateTime::parse_from_rfc3339(&at).unwrap();
        assert_eq!(run.format("%a %H:%M %z").to_string(), "Sun 00:00 +0530");

        // На сервере BusyBox: воскресенье как `7` значило бы «каждый день».
        assert_eq!(
            refusal(&input(None, "0 0 * * 7", "/never")).hint,
            Some(ScheduleHint::SundayIsZero)
        );
        let id = list().id;
        assert_eq!(act(&id, CronAction::Disable), Ok(CronWriteResult::Done));
        assert_eq!(list().run, CronRun::Disabled);

        // Неверное расписание не записывается, а прежнее правке не мешает.
        let refused = refusal(&input(None, "0 24 * * *", "/never"));
        assert_eq!(refused.field, Some(FieldName::Hour));
        sh(&mut root, "echo '0 0 ? * 1 /odd' | crontab -");
        let odd = list();
        assert_eq!(odd.run, CronRun::Unknown);
        let edited = input(Some(odd.id), &odd.schedule, "/changed");
        assert_eq!(save(&edited), Ok(CronWriteResult::Done));
        assert_eq!(sh(&mut root, "crontab -l"), "0 0 ? * 1 /changed");
        sh(&mut root, "crontab -r");
    }

    /// Сокращения живут в crontab как задачи: их видно, их можно отключить,
    /// включить и изменить, а соседние строки остаются прежними.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_nicknames_are_jobs_like_any_other() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let mut root = crate::sudo::live_tests::root_client();
        sh(&mut root, "printf '# note\\n@daily /usr/bin/backup --full  --keep 7 --quiet\\n@reboot /x\\n' | crontab -");
        let live = crate::ssh::live_tests::Live::new();
        let server = live.trusted_server(2224);
        let jobs = || {
            let mut jobs = list(&live.store, &server.id, None).unwrap().jobs;
            jobs.retain(|job| job.origin == CronOrigin::User);
            jobs
        };
        let act = |id: &str, action| run_action(&live.store, &server.id, id, action, None);

        let seen = jobs();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].command, "/usr/bin/backup --full  --keep 7 --quiet");
        assert!(matches!(seen[0].run, CronRun::Next { .. }));
        assert_eq!((&*seen[1].command, &seen[1].run), ("/x", &CronRun::AtStart));

        assert_eq!(
            act(&seen[0].id, CronAction::Disable),
            Ok(CronWriteResult::Done)
        );
        let seen = jobs();
        assert_eq!((seen[0].enabled, &seen[0].run), (false, &CronRun::Disabled));
        assert_eq!(
            act(&seen[0].id, CronAction::Enable),
            Ok(CronWriteResult::Done)
        );
        let edited = CronJobInput {
            id: Some(jobs()[1].id.clone()),
            schedule: "@hourly".to_string(),
            command: "/x  y".to_string(),
            enabled: true,
        };
        assert_eq!(
            save(&live.store, &server.id, &edited, None),
            Ok(CronWriteResult::Done)
        );
        assert_eq!(
            sh(&mut root, "crontab -l"),
            "# note\n@daily /usr/bin/backup --full  --keep 7 --quiet\n@hourly /x  y"
        );
        sh(&mut root, "crontab -r");
    }

    /// Crontab, который сервер не отдал, назван, а системные задачи показаны;
    /// на BusyBox о них сказано, что `crond` их не читает.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_crontab_that_cannot_be_read_does_not_look_empty() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let mut root = crate::sudo::live_tests::root_client();
        // Программа `crontab`, стоящая в PATH раньше настоящей.
        sh(&mut root, "test ! -e /usr/local/sbin/crontab && test ! -e /etc/cron.d/sbx-test && mkdir -p /usr/local/sbin /etc/cron.d");
        sh(&mut root, "printf '#!/bin/sh\\ncase $1 in -l) echo \"crontab: must be suid\" >&2; exit 1;; esac\\nexec /usr/bin/crontab \"$@\"\\n' > /usr/local/sbin/crontab; chmod 755 /usr/local/sbin/crontab; echo '1 2 * * * root /sys   tem' > /etc/cron.d/sbx-test");
        let live = crate::ssh::live_tests::Live::new();
        let server = live.trusted_server(2224);
        let seen = list(&live.store, &server.id, None);
        sh(&mut root, "rm /usr/local/sbin/crontab /etc/cron.d/sbx-test");
        let seen = seen.unwrap();
        let failure = seen.user_failure.unwrap();
        assert_eq!(failure.reason, CronReason::Unreadable);
        assert_eq!(failure.detail, "crontab: must be suid");
        assert_eq!(seen.program, CronKind::BusyBox);
        assert_eq!(seen.daemon, CronDaemon::Absent);
        let job = seen.jobs.iter().find(|job| job.command == "/sys   tem");
        assert!(matches!(
            job.unwrap().run,
            CronRun::Skipped {
                skip: CronSkip {
                    reason: CronSkipReason::BusyBox,
                    ..
                }
            }
        ));
    }
}
