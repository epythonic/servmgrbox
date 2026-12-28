//! Что сервер сообщает о своём cron, и когда запустятся задачи.

use super::system_files::{SystemFile, SystemJob};
use crate::cron_jobs::{CronDaemon, CronForecast, CronJob, CronOrigin, CronRun, CronSkip};
use crate::cron_schedule::{CronKind, CronSummary, CronTiming};
use crate::script_output::sections;
use chrono::{DateTime, FixedOffset, TimeDelta, Utc};

/// Скрипт, который сообщает часы сервера, программу cron и системные файлы.
/// Тот же файл запускают сценарии в `scripts/remote-writes/`.
pub(super) const LISTING_SCRIPT: &str = include_str!("../scripts/cron_listing.sh");
/// Предел вывода `LISTING_SCRIPT`.
pub(super) const LISTING_LIMIT_BYTES: usize = 4 * 1024 * 1024;
/// Сколько ближайших запусков показывает форма.
const FORECAST_RUNS: usize = 3;

/// Что сервер сообщил о своём cron.
pub(super) struct ServerCron {
    /// Часы сервера. `None`, если их не удалось прочитать.
    pub(super) now: Option<DateTime<FixedOffset>>,
    pub(super) kind: CronKind,
    pub(super) daemon: CronDaemon,
    /// Задачи системных файлов вместе с путём файла.
    pub(super) system_jobs: Vec<(String, SystemJob)>,
    /// Файлы, которые нельзя прочитать.
    pub(super) unread: Vec<String>,
    /// Файлы, показанные не целиком.
    pub(super) cut: Vec<String>,
}

/// Читает ответ `LISTING_SCRIPT`. Чего в ответе нет, то неизвестно.
pub(super) fn parse_listing(output: &str, mark: &str) -> ServerCron {
    let parts = sections(output, mark);
    let word = |name| {
        parts
            .get(name)
            .and_then(|lines| lines.first())
            .map_or("", |line| line.trim())
    };
    let kind = match word("program") {
        "debian" => CronKind::Debian,
        "cronie" => CronKind::Cronie,
        "busybox" => CronKind::BusyBox,
        _ => CronKind::Other,
    };
    let missing = parts.get("missing").map_or(&[][..], Vec::as_slice);
    let mut files = parts
        .iter()
        .filter_map(|(name, lines)| {
            let mut words = name.strip_prefix("file ")?.splitn(3, ' ');
            let number = words.next()?.parse::<usize>().ok()?;
            let facts = words.next()?.split(',').collect::<Vec<_>>();
            let path = words.next()?;
            // Скрипт дописывает к файлу перевод строки; у файла, который им
            // кончается, получается лишняя пустая строка. У остальных последняя
            // строка своя, даже если в ней один возврат каретки.
            let lines = match lines.as_slice() {
                [own @ .., ""] if !facts.contains(&"nonewline") => own,
                all => all,
            };
            Some((
                number,
                SystemFile {
                    path,
                    facts,
                    lines,
                    missing,
                },
            ))
        })
        .collect::<Vec<_>>();
    files.sort_by_key(|(number, _)| *number);
    let mut unread = parts
        .keys()
        .filter_map(|name| name.strip_prefix("unread "))
        .map(str::to_string)
        .collect::<Vec<_>>();
    unread.sort_unstable();
    ServerCron {
        now: DateTime::parse_from_str(word("clock"), "%Y-%m-%dT%H:%M:%S%z").ok(),
        kind,
        daemon: match word("daemon") {
            "running" => CronDaemon::Running,
            // У неузнанной программы (systemd-cron, fcron) и процесс может
            // называться иначе.
            "absent" if kind != CronKind::Other => CronDaemon::Absent,
            _ => CronDaemon::Hidden,
        },
        cut: files
            .iter()
            .filter(|(_, file)| file.facts.contains(&"cut"))
            .map(|(_, file)| file.path.to_string())
            .collect(),
        system_jobs: files
            .iter()
            .flat_map(|(_, file)| {
                file.jobs(kind)
                    .into_iter()
                    .map(|job| (file.path.to_string(), job))
            })
            .collect(),
        unread,
    }
}

/// Время следующего запуска. Только для показа: расписание исполняет сам cron.
///
/// Смещение пояса берётся текущее, поэтому после перевода часов прогноз может
/// ошибиться на час.
fn next_run(timing: &CronTiming, now: Option<DateTime<FixedOffset>>) -> CronRun {
    let CronTiming::Clock(schedule) = timing else {
        return CronRun::AtStart;
    };
    // Невозможную дату видно по любым часам.
    let clock = now.unwrap_or_else(|| Utc::now().fixed_offset());
    let next = schedule
        .next_after(clock.naive_local())
        .and_then(|time| time.and_local_timezone(*clock.offset()).single());
    match next {
        None => CronRun::Never,
        Some(_) if now.is_none() => CronRun::Unknown,
        Some(time) => CronRun::Next {
            at: time.to_rfc3339(),
        },
    }
}

impl ServerCron {
    /// Описание расписания и время запуска задачи.
    pub(super) fn describe(
        &self,
        schedule: &str,
        enabled: bool,
        skip: Option<CronSkip>,
        zone: Option<String>,
    ) -> (CronSummary, CronRun) {
        let timing = CronTiming::parse(schedule, self.kind).ok();
        let summary = timing.map_or(CronSummary::Custom, |timing| timing.summary());
        let zone = zone.filter(|_| self.kind == CronKind::Cronie);
        let run = match (skip, timing, zone) {
            _ if !enabled => CronRun::Disabled,
            (Some(skip), _, _) => CronRun::Skipped { skip },
            (None, None, _) => CronRun::Unknown,
            (None, Some(CronTiming::Clock(_)), Some(zone)) => CronRun::OtherZone { zone },
            (None, Some(timing), _) => next_run(&timing, self.now),
        };
        (summary, run)
    }

    /// Задачи системных файлов для показа.
    pub(super) fn listed_system_jobs(&self) -> Vec<CronJob> {
        self.system_jobs
            .iter()
            .map(|(path, job)| {
                let (summary, run) = self.describe(&job.schedule, true, job.skip, job.zone.clone());
                CronJob {
                    id: format!("system:{path}:{}", job.line),
                    origin: CronOrigin::System {
                        path: path.clone(),
                        line: job.line,
                    },
                    user: job.user.clone(),
                    schedule: job.schedule.clone(),
                    summary,
                    command: job.command.clone(),
                    enabled: true,
                    run,
                }
            })
            .collect()
    }
}

/// Ближайшие запуски введённого расписания по часам `clock`, с чтения которых
/// прошло `elapsed` секунд. Сервер для этого не нужен.
pub(super) fn forecast(timing: &CronTiming, clock: Option<&str>, elapsed: u32) -> CronForecast {
    let now = clock
        .and_then(|clock| DateTime::parse_from_rfc3339(clock).ok())
        .and_then(|clock| clock.checked_add_signed(TimeDelta::seconds(elapsed.into())));
    let run = next_run(timing, now);
    let mut runs = Vec::new();
    let mut last = run.clone();
    while let CronRun::Next { at } = last {
        let time = DateTime::parse_from_rfc3339(&at).ok();
        runs.push(at);
        if runs.len() == FORECAST_RUNS {
            break;
        }
        last = next_run(timing, time);
    }
    CronForecast {
        summary: timing.summary(),
        run,
        runs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cron_jobs::CronSkipReason;

    /// Ответ скрипта с меткой `M`, часами и программой.
    fn server(clock: &str, program: &str, rest: &str) -> ServerCron {
        parse_listing(
            &format!("M clock\n{clock}\nM program\n{program}\n{rest}"),
            "M",
        )
    }

    /// Время запуска включённой задачи без причин для пропуска.
    fn run(server: &ServerCron, schedule: &str) -> CronRun {
        server.describe(schedule, true, None, None).1
    }

    /// Прогноз считается по часам сервера. Без них или без понятного
    /// расписания времени нет.
    #[test]
    fn the_forecast_uses_the_clock_of_the_server() {
        let debian = server("2026-12-23T23:30:00+0300", "debian", "");
        let next = |at: &str| CronRun::Next { at: at.to_string() };
        assert_eq!(run(&debian, "0 2 * * *"), next("2026-12-24T02:00:00+03:00"));
        assert_eq!(run(&debian, "0 0 * * 7"), next("2026-12-27T00:00:00+03:00"));
        assert_eq!(run(&debian, "@daily"), next("2026-12-24T00:00:00+03:00"));
        assert_eq!(run(&debian, "@reboot"), CronRun::AtStart);
        assert_eq!(run(&debian, "0 0 31 2 *"), CronRun::Never);
        assert_eq!(run(&debian, "0 0 ? * *"), CronRun::Unknown);
        let busybox = server("2026-12-23T23:30:00+0300", "busybox", "");
        assert_eq!(busybox.kind, CronKind::BusyBox);
        assert_eq!(run(&busybox, "0 0 * * 7"), CronRun::Unknown);
        for output in ["", "date: not found\n", "M clock\nM program\ndebian\n"] {
            let server = parse_listing(output, "M");
            assert_eq!(run(&server, "0 2 * * *"), CronRun::Unknown, "{output:?}");
            assert_eq!(run(&server, "0 0 31 2 *"), CronRun::Never);
            assert_eq!(run(&server, "@reboot"), CronRun::AtStart);
            assert_eq!(server.daemon, CronDaemon::Hidden);
        }
    }

    /// Время не показывается, если задача не запустится или идёт по другому
    /// поясу; пояс учитывает только cronie.
    #[test]
    fn a_job_that_will_not_run_by_this_clock_has_no_time() {
        let zone = || Some("Asia/Tokyo".to_string());
        let skip = CronSkip {
            reason: CronSkipReason::Owner,
            line: None,
        };
        let of = |program: &str, schedule: &str, enabled, skip, zone| {
            server("2026-12-23T23:30:00+0300", program, "")
                .describe(schedule, enabled, skip, zone)
                .1
        };
        assert_eq!(
            of("cronie", "0 2 * * *", true, None, zone()),
            CronRun::OtherZone {
                zone: "Asia/Tokyo".to_string()
            }
        );
        assert_eq!(
            of("cronie", "@reboot", true, None, zone()),
            CronRun::AtStart
        );
        assert!(matches!(
            of("debian", "0 2 * * *", true, None, zone()),
            CronRun::Next { .. }
        ));
        assert_eq!(
            of("debian", "0 2 * * *", true, Some(skip), None),
            CronRun::Skipped { skip }
        );
        assert_eq!(
            of("debian", "0 2 * * *", false, None, None),
            CronRun::Disabled
        );
    }

    /// Незапущенной называется только программа, имя процесса которой известно.
    #[test]
    fn an_unknown_program_is_not_called_stopped() {
        let of = |program: &str| {
            server("2026-12-23T23:30:00+0300", program, "M daemon\nabsent\n").daemon
        };
        assert_eq!(of("debian"), CronDaemon::Absent);
        assert_eq!(of("busybox"), CronDaemon::Absent);
        assert_eq!(of("other"), CronDaemon::Hidden);
    }

    /// Файлы идут в порядке сервера, номера строк верны, а текст файла не
    /// может выдать себя за часть ответа.
    #[test]
    fn files_are_read_in_the_order_of_the_server() {
        let server = server(
            "2026-12-23T23:30:00+0300",
            "debian",
            "M daemon\nrunning\nM unread /etc/cron.d/b c\nM file 1 - /etc/crontab\n# note\n\n1 2 * * * root /a   b\nN daemon\n\nM file 2 nonewline,cut /etc/cron.d/z\n3 4 * * * root /c\n5 6 * * * ro\n",
        );
        assert_eq!(server.daemon, CronDaemon::Running);
        assert_eq!(server.unread, ["/etc/cron.d/b c"]);
        assert_eq!(server.cut, ["/etc/cron.d/z"]);
        let jobs = server.listed_system_jobs();
        let seen = jobs
            .iter()
            .map(|job| (&*job.id, &*job.command))
            .collect::<Vec<_>>();
        assert_eq!(
            seen,
            [
                ("system:/etc/crontab:3", "/a   b"),
                ("system:/etc/cron.d/z:1", "/c")
            ]
        );
        // Строка `N daemon` негодна, поэтому cron из Debian бросит весь файл.
        assert!(matches!(
            jobs[0].run,
            CronRun::Skipped {
                skip: CronSkip {
                    reason: CronSkipReason::BadLine,
                    line: Some(4)
                }
            }
        ));
    }

    /// После задачи стоит одинокий возврат каретки без перевода строки: последняя
    /// строка — он, а не задача.
    #[test]
    fn a_lone_carriage_return_is_the_last_line() {
        let of = |program| {
            let text = "M file 1 nonewline,cr2 /etc/crontab\n* * * * * root /a\n\r\n";
            server("2026-12-23T23:30:00+0300", program, text).listed_system_jobs()
        };
        assert!(matches!(of("cronie")[0].run, CronRun::Next { .. }));
        assert!(matches!(of("debian")[0].run, CronRun::Skipped { .. }));
    }

    /// Форма видит три запуска от нынешнего времени сервера.
    #[test]
    fn the_form_sees_the_next_three_runs() {
        let of = |schedule, clock, elapsed| {
            forecast(
                &CronTiming::parse(schedule, CronKind::Debian).unwrap(),
                clock,
                elapsed,
            )
        };
        let clock = Some("2026-12-23T23:30:00+03:00");
        assert_eq!(
            of("30 6 * * 1", clock, 0).runs,
            [
                "2026-12-28T06:30:00+03:00",
                "2027-01-04T06:30:00+03:00",
                "2027-01-11T06:30:00+03:00"
            ]
        );
        assert_eq!(
            of("31 23 * * *", clock, 60).runs[0],
            "2026-12-24T23:31:00+03:00"
        );
        let never = of("0 0 31 2 *", None, 0);
        assert_eq!((never.run, never.runs.len()), (CronRun::Never, 0));
        let start = of("@reboot", clock, 0);
        assert_eq!((start.run, start.runs.len()), (CronRun::AtStart, 0));
        let blind = of("@daily", None, 0);
        assert_eq!((blind.run, blind.runs.len()), (CronRun::Unknown, 0));
    }
}
