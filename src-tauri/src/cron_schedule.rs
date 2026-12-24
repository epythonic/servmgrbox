//! Расписание cron: проверка, время запусков и описание для показа.
//!
//! Правила взяты у программы cron, а не у библиотек для Quartz: воскресенье —
//! это `0` и `7`, а если ограничены и день месяца, и день недели, достаточно
//! совпадения любого из них (`docs/AUDIT.md`, пункт 1.5). BusyBox в нескольких
//! местах поступает иначе, поэтому вызывающий называет программу сервера.
//!
//! Модуль ничего не знает о сервере и часовых поясах: время он получает и
//! возвращает по местным часам сервера.

use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};

/// Сколько дней искать запуск. Восьми лет хватает для 29 февраля даже через
/// 2100 год, который не високосный.
const SEARCH_DAYS: u64 = 8 * 366;
/// Сокращения месяцев, начиная с первого.
const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
/// Сокращения дней недели, начиная с воскресенья.
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// Сокращения вместо пяти полей и поля, которые они значат. `@reboot` среди них
/// нет: времени у него не бывает.
const NICKNAMES: [(&str, &str); 7] = [
    ("@hourly", "0 * * * *"),
    ("@daily", "0 0 * * *"),
    ("@midnight", "0 0 * * *"),
    ("@weekly", "0 0 * * 0"),
    ("@monthly", "0 0 1 * *"),
    ("@yearly", "0 0 1 1 *"),
    ("@annually", "0 0 1 1 *"),
];
/// Сокращение для задачи, которая запускается вместе с программой cron.
const AT_START: &str = "@reboot";
/// Сколько разных времён ещё перечисляется словами.
const LISTED_TIMES: usize = 4;

/// Какая программа cron работает на сервере. Отличия проверены на cron из
/// Debian 12 и 13, cronie 1.7 и BusyBox 1.38.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CronKind {
    /// Vixie cron из Debian и Ubuntu.
    Debian,
    /// cronie: Fedora, RHEL, SUSE, Arch.
    Cronie,
    /// `crond` из BusyBox (Alpine, OpenWrt).
    BusyBox,
    /// Программа не узнана; расписания понимаются как в Vixie cron.
    Other,
}

/// Поле расписания, как его называет отказ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FieldName {
    Minute,
    Hour,
    DayOfMonth,
    Month,
    DayOfWeek,
}

/// Совет к частой ошибке в поле.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ScheduleHint {
    /// Cron этого сервера знает воскресенье только как `0` и запускал бы
    /// задачу каждый день.
    SundayIsZero,
    /// Шаг нельзя ставить после одного числа; `suggestion` — та же мысль
    /// диапазоном.
    StepNeedsRange { suggestion: String },
}

/// Почему расписание не принято.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ScheduleError {
    /// Полей не пять.
    FieldCount,
    /// Сокращение, которого не знает cron.
    Nickname { value: String },
    /// Значение одного из полей.
    Field {
        field: FieldName,
        value: String,
        hint: Option<ScheduleHint>,
    },
}

/// Описание расписания, которое интерфейс превращает в слова. Время суток — в
/// минутах от полуночи, воскресенье — `0`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum CronSummary {
    EveryMinute,
    EveryMinutes {
        step: u32,
    },
    Hourly {
        minute: u32,
    },
    EveryHours {
        step: u32,
        minute: u32,
    },
    Daily {
        times: Vec<u32>,
    },
    Weekly {
        days: Vec<u32>,
        times: Vec<u32>,
    },
    Monthly {
        day: u32,
        times: Vec<u32>,
    },
    Yearly {
        month: u32,
        day: u32,
        times: Vec<u32>,
    },
    /// Вместе с программой cron.
    AtStart,
    /// Словами не описывается.
    Custom,
}

/// Поле расписания: границы и сокращения значений.
struct Field {
    /// Название для отказа.
    name: FieldName,
    min: u32,
    max: u32,
    /// Сокращения по порядку, начиная со значения `min`.
    names: &'static [&'static str],
}

/// Поля в том порядке, в каком они стоят в crontab.
const FIELDS: [Field; 5] = [
    Field {
        name: FieldName::Minute,
        min: 0,
        max: 59,
        names: &[],
    },
    Field {
        name: FieldName::Hour,
        min: 0,
        max: 23,
        names: &[],
    },
    Field {
        name: FieldName::DayOfMonth,
        min: 1,
        max: 31,
        names: &[],
    },
    Field {
        name: FieldName::Month,
        min: 1,
        max: 12,
        names: &MONTHS,
    },
    Field {
        name: FieldName::DayOfWeek,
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

    /// Отказ, называющий поле; для частых ошибок — с советом.
    fn refusal(&self, text: &str, kind: CronKind) -> ScheduleError {
        let is_number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        let hint = if kind == CronKind::BusyBox
            && self.max == 7
            && self.parse(text, CronKind::Other).is_some()
        {
            Some(ScheduleHint::SundayIsZero)
        } else {
            text.split(',')
                .filter_map(|item| item.split_once('/'))
                .find(|(first, step)| !first.is_empty() && is_number(first) && is_number(step))
                .map(|(first, step)| ScheduleHint::StepNeedsRange {
                    suggestion: format!("{first}-{}/{step}", self.star(kind).1),
                })
        };
        ScheduleError::Field {
            field: self.name,
            value: text.to_string(),
            hint,
        }
    }

    /// Отклонит ли поле любая программа cron. Разбор строже, чем у них:
    /// `5/15` или `6-1` одни отклоняют, другие нет, и о таких полях ничего не
    /// утверждается.
    fn is_hopeless(&self, text: &str) -> bool {
        text.split(',').any(|item| {
            let (range, step) = item.split_once('/').unwrap_or((item, "1"));
            let step_is_wrong = step.is_empty()
                || step.bytes().any(|byte| !byte.is_ascii_digit())
                || step.bytes().all(|byte| byte == b'0');
            // `0~59` — случайное значение в новых cronie.
            let range_is_wrong = range != "*"
                && !range.contains('~')
                && range
                    .splitn(2, '-')
                    .any(|value| self.value(value, CronKind::Other).is_none());
            step_is_wrong || range_is_wrong
        })
    }
}

/// Расписание без знака `-` впереди: cronie такую задачу исполняет, только не
/// пишет о ней в журнал, а остальные программы знака не понимают.
fn without_quiet_mark(schedule: &str, kind: CronKind) -> &str {
    let quiet = schedule
        .strip_prefix('-')
        .filter(|_| kind == CronKind::Cronie);
    quiet.unwrap_or(schedule)
}

/// Есть ли в расписании ошибка, с которой его точно не примет программа `kind`.
pub(crate) fn is_hopeless(schedule: &str, kind: CronKind) -> bool {
    let schedule = without_quiet_mark(schedule, kind);
    if schedule.starts_with('@') {
        return schedule != AT_START && !NICKNAMES.iter().any(|(name, _)| *name == schedule);
    }
    let parts = schedule.split_whitespace().collect::<Vec<_>>();
    parts.len() != FIELDS.len()
        || FIELDS
            .iter()
            .zip(parts)
            .any(|(field, part)| field.is_hopeless(part))
}

/// Когда запускается задача.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CronTiming {
    /// Вместе с программой cron.
    AtStart,
    /// По часам.
    Clock(CronSchedule),
}

impl CronTiming {
    /// Разбирает пять полей или сокращение так, как их поймёт `kind`.
    pub(crate) fn parse(text: &str, kind: CronKind) -> Result<Self, ScheduleError> {
        let text = without_quiet_mark(text.trim(), kind);
        if text == AT_START {
            return Ok(Self::AtStart);
        }
        let fields = match NICKNAMES.iter().find(|(name, _)| *name == text) {
            Some((_, fields)) => fields,
            None if text.starts_with('@') => {
                return Err(ScheduleError::Nickname {
                    value: text.to_string(),
                });
            }
            None => text,
        };
        CronSchedule::parse(fields, kind).map(Self::Clock)
    }

    /// Описание для показа.
    pub(crate) fn summary(&self) -> CronSummary {
        match self {
            Self::AtStart => CronSummary::AtStart,
            Self::Clock(schedule) => schedule.summary(),
        }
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
    fn parse(text: &str, kind: CronKind) -> Result<Self, ScheduleError> {
        let parts = text.split_whitespace().collect::<Vec<_>>();
        let parts: [&str; 5] = parts.try_into().map_err(|_| ScheduleError::FieldCount)?;
        let mut bits = [0; 5];
        for ((field, part), bits) in FIELDS.iter().zip(parts).zip(&mut bits) {
            *bits = field
                .parse(part, kind)
                .ok_or_else(|| field.refusal(part, kind))?;
        }
        let [minutes, hours, days, months, weekdays] = bits;
        let both_days = match kind {
            // Важно, все ли значения отмечены. Нулевой день месяца отмечает
            // только `*`, поэтому `1-31` — это ограничение.
            CronKind::BusyBox => days == u64::from(u32::MAX) || weekdays & 0x7f == 0x7f,
            // Важен первый символ, поэтому `*/2` считается полем без
            // ограничения.
            CronKind::Debian | CronKind::Cronie | CronKind::Other => {
                parts[2].starts_with('*') || parts[4].starts_with('*')
            }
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

    /// Описание, выведенное из отмеченных значений, а не из записи: `*`, `0-59`
    /// и `*/1` описываются одинаково, и слова не расходятся с прогнозом.
    fn summary(&self) -> CronSummary {
        /// Отмеченные значения поля по порядку.
        fn values(bits: u64, range: std::ops::RangeInclusive<u32>) -> Vec<u32> {
            range.filter(|value| bits >> value & 1 == 1).collect()
        }
        /// Шаг, с которым значения делят круг из `size` поровну, начиная с нуля.
        fn even_step(values: &[u32], size: u32) -> Option<u32> {
            let count = u32::try_from(values.len())
                .ok()
                .filter(|count| *count > 1)?;
            let step = size / count;
            (step * count == size && (0..size).step_by(step as usize).eq(values.iter().copied()))
                .then_some(step)
        }
        let minutes = values(self.minutes, 0..=59);
        let hours = values(self.hours, 0..=23);
        let days = values(self.days, 1..=31);
        let months = values(self.months, 1..=12);
        let weekdays = values(self.weekdays, 0..=6);
        let every_date = days.len() == 31;
        let every_weekday = weekdays.len() == 7;
        let every_day = if self.both_days {
            every_date && every_weekday
        } else {
            every_date || every_weekday
        };
        let every_month = months.len() == 12;
        let times = hours
            .iter()
            .flat_map(|hour| minutes.iter().map(move |minute| hour * 60 + minute))
            .collect::<Vec<_>>();

        if every_month && every_day {
            match (even_step(&hours, 24), even_step(&minutes, 60), &minutes[..]) {
                (Some(1), Some(1), _) => return CronSummary::EveryMinute,
                (Some(1), Some(step), _) => return CronSummary::EveryMinutes { step },
                (Some(1), None, [minute]) => return CronSummary::Hourly { minute: *minute },
                (Some(step), None, [minute]) if times.len() > LISTED_TIMES => {
                    return CronSummary::EveryHours {
                        step,
                        minute: *minute,
                    };
                }
                _ => {}
            }
        }
        if times.len() > LISTED_TIMES {
            return CronSummary::Custom;
        }
        match (&months[..], &days[..]) {
            _ if every_month && every_day => CronSummary::Daily { times },
            _ if every_month && self.both_days && every_date => CronSummary::Weekly {
                days: weekdays,
                times,
            },
            (_, [day]) if every_month && self.both_days && every_weekday => {
                CronSummary::Monthly { day: *day, times }
            }
            // Даты, которой не бывает, словами не назвать: 31 февраля показалось
            // бы как 2 марта. Год взят високосный.
            ([month], [day])
                if self.both_days
                    && every_weekday
                    && NaiveDate::from_ymd_opt(2024, *month, *day).is_some() =>
            {
                CronSummary::Yearly {
                    month: *month,
                    day: *day,
                    times,
                }
            }
            _ => CronSummary::Custom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ближайшие запуски после среды 23.12.2026, 12:00.
    fn runs(schedule: &str, count: usize) -> Vec<String> {
        runs_on(CronKind::Debian, schedule, count)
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
    fn standard(schedule: &str) -> Result<CronSchedule, ScheduleError> {
        CronSchedule::parse(schedule, CronKind::Debian)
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
            assert_eq!(standard(fields), Err(ScheduleError::FieldCount), "{fields}");
        }
        assert_eq!(
            standard("0 24 * * *"),
            Err(ScheduleError::Field {
                field: FieldName::Hour,
                value: "24".to_string(),
                hint: None
            })
        );
        assert_eq!(
            standard("1,5/15 * * * *"),
            Err(ScheduleError::Field {
                field: FieldName::Minute,
                value: "1,5/15".to_string(),
                hint: Some(ScheduleHint::StepNeedsRange {
                    suggestion: "5-59/15".to_string()
                })
            })
        );
    }

    /// BusyBox: чётные дни месяца, «или» и для `*/2`, воскресенье только `0`.
    /// Ожидания сняты с настоящего `crond`.
    #[test]
    fn busybox_reads_some_schedules_differently() {
        let busybox = |schedule, count| runs_on(CronKind::BusyBox, schedule, count);
        let hint_of = |weekday: &str| match CronSchedule::parse(
            &format!("0 0 * * {weekday}"),
            CronKind::BusyBox,
        ) {
            Err(ScheduleError::Field { hint, .. }) => hint,
            other => panic!("{weekday}: {other:?}"),
        };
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
            assert_eq!(
                hint_of(sunday),
                Some(ScheduleHint::SundayIsZero),
                "{sunday}"
            );
        }
        assert_eq!(hint_of("8"), None);
    }

    /// Сокращения значат то же, что их поля; `@reboot` времени не имеет, а
    /// неизвестное слово или лишний текст после сокращения отклоняются.
    #[test]
    fn nicknames_stand_for_their_fields() {
        let parse = |text| CronTiming::parse(text, CronKind::Debian);
        assert_eq!(parse("@reboot"), Ok(CronTiming::AtStart));
        assert_eq!(parse(" @weekly "), parse("0 0 * * 0"));
        assert_eq!(parse("@midnight"), parse("@daily"));
        assert_eq!(parse("@annually"), parse("0 0 1 1 *"));
        for wrong in ["@fortnightly", "@Daily", "@daily 5", "@"] {
            assert_eq!(
                parse(wrong),
                Err(ScheduleError::Nickname {
                    value: wrong.to_string()
                })
            );
        }
        assert!(NICKNAMES
            .iter()
            .all(|(name, _)| CronTiming::parse(name, CronKind::BusyBox).is_ok()));
    }

    /// Описание получает только расписание, которое укладывается в слова
    /// целиком.
    #[test]
    fn only_a_schedule_that_fits_is_described() {
        use CronSummary::*;
        let of = |text, kind| CronTiming::parse(text, kind).unwrap().summary();
        let nine = vec![540];
        for (schedule, summary) in [
            ("* * * * *", EveryMinute),
            ("0-59 */1 1-31 * 1", EveryMinute),
            ("*/5 * * * *", EveryMinutes { step: 5 }),
            ("0,30 * * * *", EveryMinutes { step: 30 }),
            ("@hourly", Hourly { minute: 0 }),
            ("15 * * * *", Hourly { minute: 15 }),
            ("5 */4 * * *", EveryHours { step: 4, minute: 5 }),
            (
                "0 */12 * * *",
                Daily {
                    times: vec![0, 720],
                },
            ),
            (
                "30 6,18 * * *",
                Daily {
                    times: vec![390, 1110],
                },
            ),
            (
                "0 9 * * 1-5",
                Weekly {
                    days: vec![1, 2, 3, 4, 5],
                    times: nine.clone(),
                },
            ),
            (
                "0 9 * * 0-7",
                Daily {
                    times: nine.clone(),
                },
            ),
            (
                "@weekly",
                Weekly {
                    days: vec![0],
                    times: vec![0],
                },
            ),
            (
                "@monthly",
                Monthly {
                    day: 1,
                    times: vec![0],
                },
            ),
            (
                "0 9 25 12 *",
                Yearly {
                    month: 12,
                    day: 25,
                    times: nine,
                },
            ),
            (
                "0 0 29 2 *",
                Yearly {
                    month: 2,
                    day: 29,
                    times: vec![0],
                },
            ),
            ("@reboot", AtStart),
        ] {
            assert_eq!(of(schedule, CronKind::Debian), summary, "{schedule}");
        }
        for odd in [
            "7,22 3-5 1 */2 mon",
            "*/7 * * * *",
            "0 0 1 * 1",
            "0 0 */2 * *",
            "0 0 */2 * 1",
            "* 9 * * *",
            "0 9 1,15 * *",
            "0 9 * 6 *",
            "0 0 31 2 *",
            "0 0 31 4 *",
        ] {
            assert_eq!(of(odd, CronKind::Debian), Custom, "{odd}");
            assert_eq!(of(odd, CronKind::BusyBox), Custom, "{odd}");
        }
        // BusyBox понимает `1-31` вместе с днём недели как «любой из них».
        assert_eq!(
            of("0 0 1-31 * 1", CronKind::BusyBox),
            Daily { times: vec![0] }
        );
        assert_eq!(
            of("0 9 * * 1", CronKind::BusyBox),
            Weekly {
                days: vec![1],
                times: vec![540]
            }
        );
    }

    /// Негодным называется только то, что точно отклонит программа сервера.
    #[test]
    fn a_doubtful_schedule_is_not_called_hopeless() {
        for doubtful in [
            "5/15 * * * *",
            "* * * * mon/2",
            "* * * * 6-1",
            "0~59 * * * *",
            "0 0 * * 7",
            "@reboot",
            "@daily",
        ] {
            assert!(!is_hopeless(doubtful, CronKind::Debian), "{doubtful}");
        }
        for hopeless in [
            "* 25 * * *",
            "*/0 * * * *",
            "* * * january *",
            "nonsense line here x y",
            "-* * * * *",
            "* * * *",
            "1,,2 * * * *",
            "@fortnightly",
        ] {
            assert!(is_hopeless(hopeless, CronKind::Debian), "{hopeless}");
        }
        // Знак `-` впереди cronie понимает, и на время запуска он не влияет.
        assert!(!is_hopeless("-* * * * *", CronKind::Cronie));
        assert!(is_hopeless("-* 25 * * *", CronKind::Cronie));
        assert_eq!(
            CronTiming::parse("-@daily", CronKind::Cronie),
            CronTiming::parse("@daily", CronKind::Cronie)
        );
        assert!(CronTiming::parse("-@daily", CronKind::Debian).is_err());
    }
}
