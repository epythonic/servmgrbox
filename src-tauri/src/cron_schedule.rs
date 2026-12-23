//! Расписание cron из пяти полей: проверка и время следующего запуска.
//!
//! Правила взяты у программы cron, а не у библиотек для Quartz: воскресенье —
//! это `0` и `7`, а если ограничены и день месяца, и день недели, достаточно
//! совпадения любого из них (`docs/AUDIT.md`, пункт 1.5).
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
    /// Читает одно число или сокращение.
    fn value(&self, text: &str) -> Option<u32> {
        let named = self
            .names
            .iter()
            .position(|name| name.eq_ignore_ascii_case(text));
        let value = match named {
            Some(index) => self.min + u32::try_from(index).ok()?,
            None if text.bytes().all(|byte| byte.is_ascii_digit()) => text.parse().ok()?,
            None => return None,
        };
        (self.min..=self.max).contains(&value).then_some(value)
    }

    /// Читает поле целиком: список диапазонов с шагами. Значение `n` отмечено
    /// битом `n`.
    fn parse(&self, text: &str) -> Option<u64> {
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
                (self.min, self.max)
            } else if let Some((first, last)) = range.split_once('-') {
                (self.value(first)?, self.value(last)?)
            } else {
                // `5/15` — это «с пятой и дальше каждые пятнадцать».
                let first = self.value(range)?;
                (first, if step.is_some() { self.max } else { first })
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
    /// Разбирает пять полей, разделённых пробелами. Ошибка называет поле.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let parts = text.split_whitespace().collect::<Vec<_>>();
        let parts: [&str; 5] = parts
            .try_into()
            .map_err(|_| "Cron schedules need exactly five fields".to_string())?;
        let mut bits = [0; 5];
        for ((field, part), bits) in FIELDS.iter().zip(parts).zip(&mut bits) {
            *bits = field.parse(part).ok_or_else(|| {
                format!(
                    "The {} field of the schedule is not valid: {part}",
                    field.name
                )
            })?;
        }
        let [minutes, hours, days, months, weekdays] = bits;
        Ok(Self {
            minutes,
            hours,
            days,
            months,
            weekdays: (weekdays | weekdays >> 7) & 0x7f,
            // Так решает и cron: важен первый символ, поэтому `*/2` считается
            // полем без ограничения.
            both_days: parts[2].starts_with('*') || parts[4].starts_with('*'),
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
        let schedule = CronSchedule::parse(schedule).unwrap();
        let mut time = at("2026-12-23 12:00");
        let mut runs = Vec::new();
        for _ in 0..count {
            time = schedule.next_after(time).unwrap();
            runs.push(time.format("%a %Y-%m-%d %H:%M").to_string());
        }
        runs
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
        assert_eq!(
            CronSchedule::parse("0 0 * * 0-7"),
            CronSchedule::parse("0 0 * * 0-6")
        );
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
            runs("5/30,1-10/4 13 * * *", 5)
                .iter()
                .map(|run| &run[15..])
                .collect::<Vec<_>>(),
            ["13:01", "13:05", "13:09", "13:35", "13:01"]
        );
        assert_eq!(runs("59 23 31 dec *", 1), ["Thu 2026-12-31 23:59"]);
        assert_eq!(
            CronSchedule::parse("* * * * *")
                .unwrap()
                .next_after(at("2026-12-31 23:59")),
            Some(at("2027-01-01 00:00"))
        );
    }

    /// Високосный день находится и через 2100 год, а невозможная дата — никогда.
    #[test]
    fn rare_and_impossible_dates() {
        let leap = CronSchedule::parse("0 0 29 2 *").unwrap();
        assert_eq!(
            leap.next_after(at("2026-12-23 12:00")),
            Some(at("2028-02-29 00:00"))
        );
        assert_eq!(
            leap.next_after(at("2096-02-29 00:00")),
            Some(at("2104-02-29 00:00"))
        );
        for never in ["0 0 31 2 *", "0 0 31 4,6,9,11 *"] {
            let schedule = CronSchedule::parse(never).unwrap();
            assert_eq!(schedule.next_after(at("2026-12-23 12:00")), None, "{never}");
        }
    }

    /// Границы каждого поля и записи, которые не понимают все программы cron.
    #[test]
    fn values_outside_a_field_are_refused() {
        for valid in ["0 0 1 1 0", "59 23 31 12 7", "0-59/59 */1 1,31 jan-dec *"] {
            assert!(CronSchedule::parse(valid).is_ok(), "{valid}");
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
            "*/0 * * * *",
            "+5 * * * *",
            "*/+5 * * * *",
            "1- * * * *",
            "1,,2 * * * *",
            "*-5 * * * *",
            "mon * * * *",
            "99999999999 * * * *",
        ] {
            assert!(CronSchedule::parse(invalid).is_err(), "{invalid}");
        }
        for fields in ["", "* * * *", "* * * * * *"] {
            assert!(
                CronSchedule::parse(fields).unwrap_err().contains("five"),
                "{fields}"
            );
        }
        let error = CronSchedule::parse("0 24 * * *").unwrap_err();
        assert!(error.contains("hour") && error.contains("24"), "{error}");
    }
}
