//! Раздел «Cron»: список задач и изменение crontab подключённого пользователя.

mod crontab;
mod install;
mod listing;

use crate::models::{CronJob, CronJobInput, CronWriteResult};
use crate::ssh::with_client;
use crate::storage::Store;
use crontab::{apply, check_schedule, job_line, user_jobs, Change};
use install::{change_user_crontab, read_user_crontab};
use listing::{human_cron, next_cron_run, parse_listing, LISTING_LIMIT_BYTES, LISTING_SCRIPT};

/// Список задач: crontab пользователя (можно править) и системные файлы
/// `/etc/crontab` и `/etc/cron.d/*` (только чтение).
pub fn cron_jobs(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<CronJob>, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        // Crontab, который не удалось прочитать, показывается здесь пустым.
        // Любая попытка его изменить читает его заново и сообщает о сбое.
        let user_crontab = read_user_crontab(client).ok().flatten().unwrap_or_default();
        let listing =
            client.exec_posix_script_bounded(LISTING_SCRIPT, &["files"], LISTING_LIMIT_BYTES)?;
        let server = parse_listing(&listing);
        let mut jobs = user_jobs(&user_crontab)
            .into_iter()
            .map(|job| CronJob {
                id: job.id,
                source: "User crontab".to_string(),
                user: profile.username.clone(),
                human_schedule: human_cron(&job.schedule),
                // Отключённая задача не запустится.
                next_run: job
                    .enabled
                    .then(|| next_cron_run(&job.schedule, &server))
                    .flatten(),
                schedule: job.schedule,
                command: job.command,
                enabled: job.enabled,
                editable: true,
            })
            .collect::<Vec<_>>();
        for (index, line) in server.files.lines().enumerate() {
            let Some((source, cron_line)) = line.split_once('\t') else {
                continue;
            };
            let trimmed = cron_line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with('#')
                || trimmed.contains('=') && !trimmed.contains(' ')
            {
                continue;
            }
            let fields = trimmed.split_whitespace().collect::<Vec<_>>();
            if fields.len() < 7 {
                continue;
            }
            let schedule = fields[..5].join(" ");
            jobs.push(CronJob {
                id: format!("system:{source}:{index}"),
                source: source.to_string(),
                user: fields[5].to_string(),
                command: fields[6..].join(" "),
                enabled: true,
                human_schedule: human_cron(&schedule),
                next_run: next_cron_run(&schedule, &server),
                schedule,
                editable: false,
            });
        }
        Ok(jobs)
    })
}

/// Добавляет задачу (без `id`) или заменяет существующую (с `id` из списка).
///
/// Меняется только crontab подключённого пользователя. Остальные строки
/// остаются прежними; если задачу или crontab изменили на сервере, ничего не
/// записывается и возвращается ошибка с объяснением.
pub fn save_cron_job(
    store: &Store,
    server_id: &str,
    input: &CronJobInput,
    operation_id: Option<&str>,
) -> Result<CronWriteResult, String> {
    if input.command.trim().is_empty()
        || input.command.contains('\n')
        || input.command.contains('\r')
    {
        return Err("Enter a single-line cron command".to_string());
    }
    if input
        .id
        .as_deref()
        .is_some_and(|id| !id.starts_with("user:"))
    {
        return Err("System cron files are read-only here".to_string());
    }
    let line = job_line(&input.schedule, &input.command, input.enabled);
    with_client(store, server_id, operation_id, |client, _| {
        let listing = client.exec_posix_script_bounded(LISTING_SCRIPT, &[], LISTING_LIMIT_BYTES)?;
        let kind = parse_listing(&listing).kind;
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

/// Удаляет, включает или отключает задачу пользователя. Отключённая задача
/// остаётся в crontab закомментированной строкой.
pub fn cron_action(
    store: &Store,
    server_id: &str,
    id: &str,
    action: &str,
    operation_id: Option<&str>,
) -> Result<CronWriteResult, String> {
    if !id.starts_with("user:") || !matches!(action, "delete" | "enable" | "disable") {
        return Err("Unsupported cron action".to_string());
    }
    with_client(store, server_id, operation_id, |client, _| {
        change_user_crontab(client, &|current| {
            let change = match action {
                "delete" => Change::Delete { id },
                "enable" => Change::Enable { id },
                _ => Change::Disable { id },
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
        let save = |input: &CronJobInput| save_cron_job(&live.store, &server.id, input, None);
        let list = || {
            cron_jobs(&live.store, &server.id, None)
                .unwrap()
                .into_iter()
                .find(|job| job.editable)
                .unwrap()
        };

        assert_eq!(
            save(&input(None, "0 0 * * 0", "/weekly")),
            Ok(CronWriteResult::Done)
        );
        assert_eq!(sh(&mut root, "crontab -l"), "0 0 * * 0 /weekly");
        let run = DateTime::parse_from_rfc3339(&list().next_run.unwrap()).unwrap();
        assert_eq!(run.format("%a %H:%M %z").to_string(), "Sun 00:00 +0530");

        // На сервере BusyBox: воскресенье как `7` значило бы «каждый день».
        assert!(save(&input(None, "0 0 * * 7", "/never"))
            .unwrap_err()
            .contains("every day"));
        let id = list().id;
        let disabled = cron_action(&live.store, &server.id, &id, "disable", None);
        assert_eq!(disabled, Ok(CronWriteResult::Done));
        assert_eq!(list().next_run, None);

        // Неверное расписание не записывается, а прежнее правке не мешает.
        assert!(save(&input(None, "0 24 * * *", "/never"))
            .unwrap_err()
            .contains("hour"));
        sh(&mut root, "echo '0 0 ? * 1 /odd' | crontab -");
        let odd = list();
        assert_eq!(odd.next_run, None);
        let edited = input(Some(odd.id), &odd.schedule, "/changed");
        assert_eq!(save(&edited), Ok(CronWriteResult::Done));
        assert_eq!(sh(&mut root, "crontab -l"), "0 0 ? * 1 /changed");
        sh(&mut root, "crontab -r");
    }
}
