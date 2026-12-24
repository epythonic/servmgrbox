//! Расписание cron из пяти полей: проверка и время следующего запуска.
//!
//! Правила взяты у программы cron, а не у библиотек для Quartz: воскресенье —
//! это `0` и `7`, а если ограничены и день месяца, и день недели, достаточно
//! совпадения любого из них (`docs/AUDIT.md`, пункт 1.5). BusyBox в нескольких
//! местах поступает иначе, поэтому вызывающий называет программу сервера.
//!
//! Модуль ничего не знает о сервере и часовых поясах: время он получает и
//! возвращает по местным часам сервера.

use chrono::{Datelike, Days, NaiveDateTime, NaiveTime, Timelike};

/// Сколько дней искать запуск. Восьми лет хватает для 29 февраля даже через
/// 2100 год, который не високосный.
const SEARCH_DAYS: u64 = 8 * 366;
/// Сокращения месяцев, начиная с первого.
const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
/// Сокращения дней недели, начиная с воскресенья.
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// Какая программа cron исполняет расписание. Отличия BusyBox проверены на
/// версии 1.38.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CronKind {
    /// Vixie cron и его потомки: Debian cron, cronie.
    Standard,
    /// `crond` из BusyBox (Alpine, OpenWrt).
    BusyBox,
}

/// Поле расписания: границы и сокращения значений.
struct Field {
    /// Название для сообщения об ошибке.
    name: &'static str,
    min: u32,
    max: u32,
    /// Сокращения по порядку, начиная со значения `min`.
    names: &'static [&'static str],
}

/// Поля в том порядке, в каком они стоят в crontab.
const FIELDS: [Field; 5] = [
    Field {
        name: "minute",
        min: 0,
        max: 59,
        names: &[],
    },
    Field {
        name: "hour",
        min: 0,
        max: 23,
        names: &[],
    },
    Field {
        name: "day of month",
        min: 1,
        max: 31,
        names: &[],
    },
    Field {
        name: "month",
        min: 1,
        max: 12,
        names: &MONTHS,
    },
    Field {
        name: "day of week",
        min: 0,
        max: 7,
        names: &WEEKDAYS,
    },
];

impl Field {
    /// Читает одно число или сокращение. Воскресенье как `7` ломает у BusyBox
    /// всё поле, даже если это только граница диапазона, поэтому не читается.
    fn value(&self, text: &str, kind: CronKind) -> Option<u32> {
        let named = self
            .names
            .iter()
            .position(|name| name.eq_ignore_ascii_case(text));
        let value = match named {
            Some(index) => self.min + u32::try_from(index).ok()?,
            None if text.bytes().all(|byte| byte.is_ascii_digit()) => text.parse().ok()?,
            None => return None,
        };
        (self.min..=self.star(kind).1)
            .contains(&value)
            .then_some(value)
    }

    /// Читает поле целиком: список диапазонов с шагами. Значение `n` отмечено
    /// битом `n`.
    fn parse(&self, text: &str, kind: CronKind) -> Option<u64> {
        let mut bits = 0;
        for item in text.split(',') {
            let (range, step) = match item.split_once('/') {
                Some((range, step)) => {
                    let digits = step.bytes().all(|byte| byte.is_ascii_digit());
                    let step = step
                        .parse::<usize>()
                        .ok()
                        .filter(|step| digits && *step > 0)?;
                    (range, Some(step))
                }
                None => (item, None),
            };
            let (first, last) = if range == "*" {
                self.star(kind)
            } else if let Some((first, last)) = range.split_once('-') {
                (self.value(first, kind)?, self.value(last, kind)?)
            } else {
                // `5/15` одни программы отклоняют, другие понимают как `5`.
                if step.is_some() {
                    return None;
                }
                let value = self.value(range, kind)?;
                (value, value)
            };
            if first > last {
                return None;
            }
            for value in (first..=last).step_by(step.unwrap_or(1)) {
                bits |= 1 << value;
            }
        }
        Some(bits)
    }

    /// Какие значения обозначает `*`. BusyBox считает дни месяца с нуля, поэтому
    /// `*/2` у него — чётные дни, а не нечётные, и не знает воскресенья как `7`.
    fn star(&self, kind: CronKind) -> (u32, u32) {
        match (kind, self.max) {
            (CronKind::BusyBox, 31) => (0, 31),
            (CronKind::BusyBox, 7) => (0, 6),
            _ => (self.min, self.max),
        }
    }

    /// Почему поле не принято; для частых ошибок — с советом.
    fn refusal(&self, text: &str, kind: CronKind) -> String {
        let mut message = format!(
            "The {} field of the schedule is not valid: {text}",
            self.name
        );
        let is_number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        if kind == CronKind::BusyBox
            && self.max == 7
            && self.parse(text, CronKind::Standard).is_some()
        {
            message.push_str(
                ". Cron on this server would run the job every day: it knows Sunday only as 0",
            );
        } else if let Some((first, step)) = text
            .split(',')
            .filter_map(|item| item.split_once('/'))
            .find(|(first, step)| !first.is_empty() && is_number(first) && is_number(step))
        {
            message.push_str(&format!(
                ". Write {first}-{}/{step} instead of {first}/{step}",
                self.star(kind).1
            ));
        }
        message
    }
}

/// Разобранное расписание.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CronSchedule {
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    /// Воскресенье — бит 0.
    weekdays: u64,
    /// День месяца и день недели должны совпасть оба. Иначе хватает любого.
    both_days: bool,
}

impl CronSchedule {
    /// Разбирает пять полей, разделённых пробелами, так, как их поймёт `kind`.
    /// Ошибка называет поле.
    pub(crate) fn parse(text: &str, kind: CronKind) -> Result<Self, String> {
        let parts = text.split_whitespace().collect::<Vec<_>>();
        let parts: [&str; 5] = parts
            .try_into()
            .map_err(|_| "Cron schedules need exactly five fields".to_string())?;
        let mut bits = [0; 5];
        for ((field, part), bits) in FIELDS.iter().zip(parts).zip(&mut bits) {
            *bits = field
                .parse(part, kind)
                .ok_or_else(|| field.refusal(part, kind))?;
        }
        let [minutes, hours, days, months, weekdays] = bits;
        let both_days = match kind {
            // Важен первый символ, поэтому `*/2` считается полем без
            // ограничения.
            CronKind::Standard => parts[2].starts_with('*') || parts[4].starts_with('*'),
            // Важно, все ли значения отмечены. Нулевой день месяца отмечает
            // только `*`, поэтому `1-31` — это ограничение.
            CronKind::BusyBox => days == u64::from(u32::MAX) || weekdays & 0x7f == 0x7f,
        };
        Ok(Self {
            minutes,
            hours,
            days,
            months,
            weekdays: (weekdays | weekdays >> 7) & 0x7f,
            both_days,
        })
    }

    /// Первый запуск строго позже `after`. `None`, если его не будет:
    /// например, 31 февраля.
    pub(crate) fn next_after(&self, after: NaiveDateTime) -> Option<NaiveDateTime> {
        let has = |bits: u64, value: u32| bits >> value & 1 == 1;
        for offset in 0..=SEARCH_DAYS {
            let date = after.date().checked_add_days(Days::new(offset))?;
            let day = has(self.days, date.day());
            let weekday = has(self.weekdays, date.weekday().num_days_from_sunday());
            let day_matches = if self.both_days {
                day && weekday
            } else {
                day || weekday
            };
            if !has(self.months, date.month()) || !day_matches {
                continue;
            }
            let earliest = if offset == 0 {
                after.hour() * 60 + after.minute() + 1
            } else {
                0
            };
            let found = (earliest..24 * 60)
                .find(|minute| has(self.hours, minute / 60) && has(self.minutes, minute % 60));
            if let Some(minute) = found {
                return Some(date.and_time(NaiveTime::from_hms_opt(minute / 60, minute % 60, 0)?));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ближайшие запуски после среды 23.12.2026, 12:00.
    fn runs(schedule: &str, count: usize) -> Vec<String> {
        runs_on(CronKind::Standard, schedule, count)
    }

    /// То же для заданной программы cron.
    fn runs_on(kind: CronKind, schedule: &str, count: usize) -> Vec<String> {
        let schedule = CronSchedule::parse(schedule, kind).unwrap();
        let mut time = at("2026-12-23 12:00");
        let mut runs = Vec::new();
        for _ in 0..count {
            time = schedule.next_after(time).unwrap();
            runs.push(time.format("%a %Y-%m-%d %H:%M").to_string());
        }
        runs
    }

    /// Разбор по правилам Vixie cron.
    fn standard(schedule: &str) -> Result<CronSchedule, String> {
        CronSchedule::parse(schedule, CronKind::Standard)
    }

    /// Время из текста.
    fn at(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap()
    }

    /// Воскресенье — `0`, `7` и `sun`, остальные дни считаются от него.
    #[test]
    fn weekdays_are_numbered_like_cron_does() {
        for sunday in ["0", "7", "SUN", "sun", "7-7", "0,7"] {
            assert_eq!(
                runs(&format!("0 0 * * {sunday}"), 2),
                ["Sun 2026-12-27 00:00", "Sun 2027-01-03 00:00"],
                "{sunday}"
            );
        }
        assert_eq!(runs("0 0 * * 6", 1), ["Sat 2026-12-26 00:00"]);
        for workdays in ["1-5", "MON-FRI", "mon,2,WED,4-5"] {
            assert_eq!(
                runs(&format!("0 9 * * {workdays}"), 3),
                [
                    "Thu 2026-12-24 09:00",
                    "Fri 2026-12-25 09:00",
                    "Mon 2026-12-28 09:00"
                ],
                "{workdays}"
            );
        }
        assert_eq!(
            runs("0 0 * * 5-7", 3),
            [
                "Fri 2026-12-25 00:00",
                "Sat 2026-12-26 00:00",
                "Sun 2026-12-27 00:00"
            ]
        );
        assert_eq!(standard("0 0 * * 0-7"), standard("0 0 * * 0-6"));
    }

    /// Если ограничены оба дня, хватает любого; `*` в начале поля снимает это
    /// правило.
    #[test]
    fn either_restricted_day_is_enough() {
        assert_eq!(
            runs("0 0 1 * 1", 3),
            [
                "Mon 2026-12-28 00:00",
                "Fri 2027-01-01 00:00",
                "Mon 2027-01-04 00:00"
            ]
        );
        assert_eq!(runs("0 0 1 * *", 1), ["Fri 2027-01-01 00:00"]);
        // Каждый нечётный день месяца, который пришёлся на понедельник.
        assert_eq!(
            runs("0 0 */2 * 1", 2),
            ["Mon 2027-01-11 00:00", "Mon 2027-01-25 00:00"]
        );
    }

    /// Шаги, списки и диапазоны; запуск всегда позже времени отсчёта.
    #[test]
    fn steps_lists_and_ranges_are_expanded() {
        assert_eq!(
            runs("*/25 12 * * *", 3),
            [
                "Wed 2026-12-23 12:25",
                "Wed 2026-12-23 12:50",
                "Thu 2026-12-24 12:00"
            ]
        );
        assert_eq!(
            runs("35,1-10/4 13 * * *", 5)
                .iter()
                .map(|run| &run[15..])
                .collect::<Vec<_>>(),
            ["13:01", "13:05", "13:09", "13:35", "13:01"]
        );
        assert_eq!(runs("59 23 31 dec *", 1), ["Thu 2026-12-31 23:59"]);
        assert_eq!(
            standard("* * * * *")
                .unwrap()
                .next_after(at("2026-12-31 23:59")),
            Some(at("2027-01-01 00:00"))
        );
    }

    /// Високосный день находится и через 2100 год, а невозможная дата — никогда.
    #[test]
    fn rare_and_impossible_dates() {
        let leap = standard("0 0 29 2 *").unwrap();
        assert_eq!(
            leap.next_after(at("2026-12-23 12:00")),
            Some(at("2028-02-29 00:00"))
        );
        assert_eq!(
            leap.next_after(at("2096-02-29 00:00")),
            Some(at("2104-02-29 00:00"))
        );
        for never in ["0 0 31 2 *", "0 0 31 4,6,9,11 *"] {
            let schedule = standard(never).unwrap();
            assert_eq!(schedule.next_after(at("2026-12-23 12:00")), None, "{never}");
        }
    }

    /// Границы каждого поля и записи, которые не понимают все программы cron.
    #[test]
    fn values_outside_a_field_are_refused() {
        for valid in ["0 0 1 1 0", "59 23 31 12 7", "0-59/59 */1 1,31 jan-dec *"] {
            assert!(standard(valid).is_ok(), "{valid}");
        }
        for invalid in [
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * 32 * *",
            "* * * 0 *",
            "* * * 13 *",
            "* * * * 8",
            "* * L * *",
            "* * ? * *",
            "* * * * 5-1",
            "5/15 * * * *",
            "* * * * mon/2",
            "*/0 * * * *",
            "+5 * * * *",
            "*/+5 * * * *",
            "1- * * * *",
            "1,,2 * * * *",
            "*-5 * * * *",
            "mon * * * *",
            "99999999999 * * * *",
        ] {
            assert!(standard(invalid).is_err(), "{invalid}");
        }
        for fields in ["", "* * * *", "* * * * * *"] {
            assert!(standard(fields).unwrap_err().contains("five"), "{fields}");
        }
        let error = standard("0 24 * * *").unwrap_err();
        assert!(error.contains("hour") && error.contains("24"), "{error}");
        let error = standard("1,5/15 * * * *").unwrap_err();
        assert!(error.contains("Write 5-59/15 instead"), "{error}");
    }

    /// BusyBox: чётные дни месяца, «или» и для `*/2`, воскресенье только `0`.
    /// Ожидания сняты с настоящего `crond`.
    #[test]
    fn busybox_reads_some_schedules_differently() {
        let busybox = |schedule, count| runs_on(CronKind::BusyBox, schedule, count);
        assert_eq!(
            busybox("0 0 */2 * *", 4),
            [
                "Thu 2026-12-24 00:00",
                "Sat 2026-12-26 00:00",
                "Mon 2026-12-28 00:00",
                "Wed 2026-12-30 00:00"
            ]
        );
        assert_eq!(
            busybox("0 0 */10 * 5", 4),
            [
                "Fri 2026-12-25 00:00",
                "Wed 2026-12-30 00:00",
                "Fri 2027-01-01 00:00",
                "Fri 2027-01-08 00:00"
            ]
        );
        // Для BusyBox `1-31` — ограничение, а `0-6` нет.
        assert_eq!(busybox("0 0 1-31 * 1", 1), ["Thu 2026-12-24 00:00"]);
        assert_eq!(busybox("0 0 1 * 0-6", 1), ["Fri 2027-01-01 00:00"]);
        for same in [
            "0 0 * * 0",
            "0 9 * * 1-5",
            "*/20 */6 1 */2 *",
            "0 0 1 * 1",
            "0 0 * * *",
        ] {
            assert_eq!(busybox(same, 5), runs(same, 5), "{same}");
        }
        for sunday in ["7", "5-7", "0,7", "0-7", "1-7/5"] {
            let error =
                CronSchedule::parse(&format!("0 0 * * {sunday}"), CronKind::BusyBox).unwrap_err();
            assert!(error.contains("every day"), "{sunday}: {error}");
        }
        let error = CronSchedule::parse("0 0 * * 8", CronKind::BusyBox).unwrap_err();
        assert!(!error.contains("every day"), "{error}");
    }
}
