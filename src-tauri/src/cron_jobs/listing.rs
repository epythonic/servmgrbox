//! Что сервер сообщает о своём cron и как это показать в списке.

use crate::cron_schedule::{CronKind, CronSchedule};
use chrono::{DateTime, FixedOffset};

/// Скрипт, который сообщает часы сервера, вид программы cron и системные файлы.
/// Тот же файл запускают сценарии в `scripts/remote-writes/`.
pub(super) const LISTING_SCRIPT: &str = include_str!("../scripts/cron_listing.sh");
/// Предел вывода `LISTING_SCRIPT`.
pub(super) const LISTING_LIMIT_BYTES: usize = 4 * 1024 * 1024;

/// Что сервер сообщил о своём cron.
pub(super) struct ServerCron<'a> {
    /// Часы сервера. `None`, если их не удалось прочитать.
    pub(super) now: Option<DateTime<FixedOffset>>,
    pub(super) kind: CronKind,
    /// Строки системных файлов: имя файла, табуляция, текст.
    pub(super) files: &'a str,
}

/// Время следующего запуска в формате RFC 3339 по часам сервера. `None`, если
/// часы неизвестны, расписание не понято или никогда не наступит. Только для
/// показа: расписание исполняет сам cron.
///
/// Смещение пояса берётся текущее, поэтому после перевода часов прогноз может
/// ошибиться на час.
pub(super) fn next_cron_run(schedule: &str, server: &ServerCron<'_>) -> Option<String> {
    let now = server.now?;
    CronSchedule::parse(schedule, server.kind)
        .ok()?
        .next_after(now.naive_local())?
        .and_local_timezone(*now.offset())
        .single()
        .map(|time| time.to_rfc3339())
}

/// Читает ответ `LISTING_SCRIPT`.
pub(super) fn parse_listing(text: &str) -> ServerCron<'_> {
    let (clock, rest) = text.split_once('\n').unwrap_or((text, ""));
    let (kind, files) = rest.split_once('\n').unwrap_or((rest, ""));
    ServerCron {
        now: DateTime::parse_from_str(clock.trim(), "%Y-%m-%dT%H:%M:%S%z").ok(),
        kind: if kind.trim() == "busybox" {
            CronKind::BusyBox
        } else {
            CronKind::Standard
        },
        files,
    }
}

/// Словесное описание распространённых расписаний.
pub(super) fn human_cron(value: &str) -> String {
    match value.trim() {
        "* * * * *" => "Every minute",
        "0 * * * *" => "Every hour",
        "0 0 * * *" => "Every day at midnight",
        "0 0 * * 0" => "Every Sunday at midnight",
        "0 0 1 * *" => "On the first day of every month",
        other if other.starts_with("*/") && other.ends_with(" * * * *") => {
            "At a regular minute interval"
        }
        _ => "Custom schedule",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Прогноз считается по часам сервера. Без них или без понятного
    /// расписания времени нет.
    #[test]
    fn the_forecast_uses_the_clock_of_the_server() {
        let server = parse_listing("2026-12-23T23:30:00+0300\nother\n/etc/crontab\tline\n");
        assert_eq!(server.files, "/etc/crontab\tline\n");
        assert_eq!(
            next_cron_run("0 2 * * *", &server).as_deref(),
            Some("2026-12-24T02:00:00+03:00")
        );
        assert!(next_cron_run("0 0 * * 7", &server).is_some());
        assert_eq!(next_cron_run("0 0 31 2 *", &server), None);
        assert_eq!(next_cron_run("0 0 ? * *", &server), None);
        let busybox = parse_listing("2026-12-23T23:30:00+0300\nbusybox\n");
        assert_eq!((busybox.kind, busybox.files), (CronKind::BusyBox, ""));
        assert_eq!(next_cron_run("0 0 * * 7", &busybox), None);
        for listing in ["", "date: not found\n", "\nother\n/etc/crontab\tline"] {
            let server = parse_listing(listing);
            assert_eq!(next_cron_run("0 2 * * *", &server), None, "{listing:?}");
        }
    }
}
