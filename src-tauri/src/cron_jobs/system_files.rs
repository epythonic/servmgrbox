//! Задачи из `/etc/crontab` и `/etc/cron.d` и то, исполнит ли их cron.
//!
//! Каждая программа cron молча пропускает часть файлов. Правила сняты с
//! настоящих программ (24.12.2026: cron из Debian 12 и 13, cronie 1.7,
//! BusyBox 1.38), а не взяты из документации. О программе, которую приложение
//! не узнало, ничего не утверждается.

use super::crontab::{assignment, split_job};
use crate::cron_jobs::{CronSkip, CronSkipReason};
use crate::cron_schedule::{is_hopeless, CronKind};

/// Файл, общий для всех программ; остальные лежат в `/etc/cron.d`.
const MAIN_FILE: &str = "/etc/crontab";

/// Системный файл cron в том виде, в каком его описал `cron_listing.sh`.
pub(super) struct SystemFile<'a> {
    pub(super) path: &'a str,
    /// Что в файле насторожит cron; слова перечислены в заголовке скрипта.
    pub(super) facts: Vec<&'a str>,
    pub(super) lines: &'a [&'a str],
    /// Пользователи, которых на сервере нет.
    pub(super) missing: &'a [&'a str],
}

/// Задача системного файла.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct SystemJob {
    /// Номер строки файла, начиная с 1.
    pub(super) line: usize,
    pub(super) schedule: String,
    pub(super) user: String,
    /// Команда как записана, со всеми внутренними пробелами.
    pub(super) command: String,
    /// Почему cron этого сервера её не запустит.
    pub(super) skip: Option<CronSkip>,
    /// Пояс из `CRON_TZ`, стоящего выше задачи.
    pub(super) zone: Option<String>,
}

impl SystemFile<'_> {
    /// Есть ли у файла такое свойство.
    fn is(&self, fact: &str) -> bool {
        self.facts.contains(&fact)
    }

    /// Строки, которые можно разбирать: у обрезанного файла последняя неполна.
    fn whole_lines(&self) -> &[&str] {
        if self.is("cut") {
            &self.lines[..self.lines.len().saturating_sub(1)]
        } else {
            self.lines
        }
    }

    /// Номер последней строки, если это не комментарий и перевода строки после
    /// неё нет.
    fn unfinished_line(&self) -> Option<usize> {
        let last = self.lines.last()?.trim_start();
        (self.is("nonewline") && !self.is("cut") && !last.is_empty() && !last.starts_with('#'))
            .then_some(self.lines.len())
    }

    /// Почему программа пропустит файл целиком.
    fn skip(&self, kind: CronKind) -> Option<CronSkip> {
        let whole = |reason| Some(CronSkip { reason, line: None });
        let debian = kind == CronKind::Debian;
        match kind {
            CronKind::Other => return None,
            CronKind::BusyBox => return whole(CronSkipReason::BusyBox),
            CronKind::Debian | CronKind::Cronie => {}
        }
        if self.path != MAIN_FILE && !is_accepted_name(self.path, kind) {
            return whole(CronSkipReason::FileName);
        }
        if self.is("owner") || debian && self.is("linkowner") {
            return whole(CronSkipReason::Owner);
        }
        if self.is("writable") {
            return whole(CronSkipReason::Writable);
        }
        if !debian {
            return self
                .is("exec")
                .then(|| whole(CronSkipReason::Executable))
                .flatten();
        }
        // Дальше — то, на чём cron из Debian бросает весь файл, а cronie нет.
        if self.is("links") {
            return whole(CronSkipReason::HardLinks);
        }
        let carriage_return = self.facts.iter().find_map(|fact| {
            Some(CronSkip {
                reason: CronSkipReason::CarriageReturn,
                line: Some(fact.strip_prefix("cr")?.parse().ok()?),
            })
        });
        let broken = self
            .whole_lines()
            .iter()
            .enumerate()
            .find_map(|(index, line)| {
                Some(CronSkip {
                    reason: self.fault(line, kind)?,
                    line: Some(index + 1),
                })
            });
        // Называется первая из негодных строк: с неё и начнут чинить.
        let first = broken
            .into_iter()
            .chain(carriage_return)
            .min_by_key(|skip| skip.line);
        first.or_else(|| {
            self.unfinished_line().map(|line| CronSkip {
                reason: CronSkipReason::NoNewline,
                line: Some(line),
            })
        })
    }

    /// Почему cron не примет эту строку; `None`, если примет или это не ясно.
    /// Cron из Debian из-за такой строки бросает весь файл, cronie — только её.
    fn fault(&self, line: &str, kind: CronKind) -> Option<CronSkipReason> {
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') || assignment(text.as_bytes()).is_some() {
            return None;
        }
        // После расписания нет даже пользователя.
        let Some((schedule, rest)) = split_job(line.as_bytes()) else {
            return Some(CronSkipReason::BadLine);
        };
        if is_hopeless(&schedule, kind) {
            return Some(CronSkipReason::BadLine);
        }
        // Пустую команду cron принимает, но имя пользователя должно кончаться
        // пробелом.
        if !rest.iter().any(u8::is_ascii_whitespace) && !line.ends_with([' ', '\t']) {
            return Some(CronSkipReason::BadLine);
        }
        let user = rest.split(u8::is_ascii_whitespace).next()?;
        self.missing
            .iter()
            .any(|name| name.as_bytes() == user)
            .then_some(CronSkipReason::NoUser)
    }

    /// Задачи файла по порядку строк.
    pub(super) fn jobs(&self, kind: CronKind) -> Vec<SystemJob> {
        let file_skip = self.skip(kind);
        let unfinished = (kind == CronKind::Cronie)
            .then(|| self.unfinished_line())
            .flatten();
        let mut zone = None;
        let mut jobs = Vec::new();
        for (index, text) in self.whole_lines().iter().enumerate() {
            if let Some((name, value)) = assignment(text.as_bytes()) {
                if name == b"CRON_TZ" {
                    zone = (!value.is_empty()).then(|| String::from_utf8_lossy(value).to_string());
                }
                continue;
            }
            let Some((schedule, rest)) = split_job(text.as_bytes()) else {
                continue;
            };
            let rest = String::from_utf8_lossy(rest);
            let Some((user, command)) = rest.split_once(|c: char| c.is_ascii_whitespace()) else {
                continue;
            };
            let line = index + 1;
            let own_skip = if unfinished == Some(line) {
                Some(CronSkipReason::NoNewline)
            } else if kind == CronKind::Cronie {
                self.fault(text, kind)
            } else {
                None
            }
            .map(|reason| CronSkip {
                reason,
                line: Some(line),
            });
            jobs.push(SystemJob {
                line,
                user: user.to_string(),
                command: command.trim_start().to_string(),
                skip: file_skip.or(own_skip),
                zone: zone.clone(),
                schedule,
            });
        }
        jobs
    }
}

/// Читает ли программа файл `/etc/cron.d` с таким именем.
fn is_accepted_name(path: &str, kind: CronKind) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    if kind == CronKind::Debian {
        return name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    }
    !name.starts_with(['.', '#'])
        && ![".rpmsave", ".rpmorig", ".rpmnew", "~"]
            .iter()
            .any(|ending| name.ends_with(ending))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Причины пропуска задач файла по порядку.
    fn skips(
        kind: CronKind,
        path: &str,
        facts: &[&str],
        lines: &[&str],
    ) -> Vec<Option<(CronSkipReason, Option<usize>)>> {
        let file = SystemFile {
            path,
            facts: facts.to_vec(),
            lines,
            missing: &["gone"],
        };
        file.jobs(kind)
            .into_iter()
            .map(|job| job.skip.map(|skip| (skip.reason, skip.line)))
            .collect()
    }

    /// Правила повторяют то, что настоящие программы сделали с такими файлами.
    #[test]
    fn files_are_skipped_the_way_real_programs_skip_them() {
        use CronSkipReason::*;
        let job = ["* * * * * root /x"];
        let of = |kind, path: &str, facts: &[&str]| {
            skips(kind, path, facts, &job)[0].map(|(reason, _)| reason)
        };
        for (path, facts, debian, cronie) in [
            ("/etc/crontab", &[][..], None, None),
            ("/etc/cron.d/a_b-1", &[], None, None),
            ("/etc/cron.d/a.bak", &[], Some(FileName), None),
            ("/etc/cron.d/with space", &[], Some(FileName), None),
            ("/etc/cron.d/a.rpmsave", &[], Some(FileName), Some(FileName)),
            ("/etc/cron.d/a.rpmnew", &[], Some(FileName), Some(FileName)),
            ("/etc/cron.d/a.rpmorig", &[], Some(FileName), Some(FileName)),
            ("/etc/cron.d/a~", &[], Some(FileName), Some(FileName)),
            ("/etc/cron.d/#a", &[], Some(FileName), Some(FileName)),
            ("/etc/cron.d/a#", &[], Some(FileName), None),
            (
                "/etc/cron.d/a",
                &["writable"],
                Some(Writable),
                Some(Writable),
            ),
            (
                "/etc/crontab",
                &["writable"],
                Some(Writable),
                Some(Writable),
            ),
            ("/etc/crontab", &["owner"], Some(Owner), Some(Owner)),
            ("/etc/cron.d/a", &["linkowner"], Some(Owner), None),
            ("/etc/cron.d/a", &["exec"], None, Some(Executable)),
            ("/etc/crontab", &["exec"], None, Some(Executable)),
            ("/etc/cron.d/a", &["links"], Some(HardLinks), None),
            ("/etc/crontab", &["links"], Some(HardLinks), None),
        ] {
            assert_eq!(
                of(CronKind::Debian, path, facts),
                debian,
                "{path} {facts:?}"
            );
            assert_eq!(
                of(CronKind::Cronie, path, facts),
                cronie,
                "{path} {facts:?}"
            );
            assert_eq!(of(CronKind::BusyBox, path, facts), Some(BusyBox));
            assert_eq!(of(CronKind::Other, path, facts), None);
        }
    }

    /// Одна негодная строка отключает в Debian весь файл, а в cronie — только
    /// себя.
    #[test]
    fn a_bad_line_costs_debian_the_whole_file() {
        use CronSkipReason::*;
        let run = |kind, facts: &[&str], lines: &[&str]| skips(kind, "/etc/crontab", facts, lines);
        let nonsense = [
            "* * * * * root /a",
            "",
            "nonsense here",
            "* * * * * root /b",
        ];
        let bad = Some((BadLine, Some(3)));
        assert_eq!(run(CronKind::Debian, &[], &nonsense), [bad, bad]);
        assert_eq!(run(CronKind::Cronie, &[], &nonsense), [None, None]);

        let hour = ["* 25 * * * root /a", "* * * * * root /b"];
        let bad = Some((BadLine, Some(1)));
        assert_eq!(run(CronKind::Debian, &[], &hour), [bad, bad]);
        assert_eq!(run(CronKind::Cronie, &[], &hour), [bad, None]);
        assert_eq!(run(CronKind::Other, &[], &hour), [None, None]);

        let last = ["* * * * * root /a", "* * * * * root /b"];
        let cut_off = Some((NoNewline, Some(2)));
        let facts = &["nonewline"];
        assert_eq!(run(CronKind::Debian, facts, &last), [cut_off, cut_off]);
        assert_eq!(run(CronKind::Cronie, facts, &last), [None, cut_off]);
        let comment = ["* * * * * root /a", "# end"];
        assert_eq!(run(CronKind::Debian, facts, &comment), [None]);
        // У обрезанного файла настоящий конец неизвестен, а последняя
        // показанная строка неполна.
        assert_eq!(run(CronKind::Debian, &["nonewline", "cut"], &last), [None]);

        // Пакет удалён вместе с пользователем, а его файл остался.
        let user = ["* * * * * gone /a", "@daily root /b"];
        let nobody = Some((NoUser, Some(1)));
        assert_eq!(run(CronKind::Debian, &[], &user), [nobody, nobody]);
        assert_eq!(run(CronKind::Cronie, &[], &user), [nobody, None]);
        assert_eq!(run(CronKind::Other, &[], &user), [None, None]);

        let file = SystemFile {
            path: "/etc/crontab",
            facts: Vec::new(),
            lines: &[],
            missing: &[],
        };
        let is_broken = |line| file.fault(line, CronKind::Debian).is_some();
        assert_eq!(file.fault("-* * * * * root /x", CronKind::Cronie), None);
        // Файл из Windows: пустая строка с возвратом каретки.
        let windows = ["* * * * * root /a", "", "* * * * * root"];
        let returned = Some((CarriageReturn, Some(2)));
        assert_eq!(run(CronKind::Debian, &["cr2"], &windows), [returned]);
        assert_eq!(run(CronKind::Cronie, &["cr2"], &windows), [None]);
        let without_command = Some((BadLine, Some(3)));
        assert_eq!(run(CronKind::Debian, &["cr7"], &windows), [without_command]);

        for fine in [
            "* * * * * root ",
            "A = b",
            "\tMAILTO=\"\"",
            "  # note",
            "5/15 * * * * root /x",
            "@daily root /x",
        ] {
            assert!(!is_broken(fine), "{fine}");
        }
        for broken in [
            "* * * * *",
            "* * * * * root",
            "@daily",
            "@fortnightly root /x",
            "-* * * * * root /x",
        ] {
            assert!(is_broken(broken), "{broken}");
        }
    }

    /// Пользователь и команда читаются как записаны; пояс действует на задачи
    /// ниже себя.
    #[test]
    fn jobs_keep_their_text_and_zone() {
        let file = SystemFile {
            path: "/etc/crontab",
            facts: Vec::new(),
            missing: &[],
            lines: &[
                "# note",
                "@reboot\troot   echo \"a   b\"  ",
                "CRON_TZ = 'Asia/Tokyo'",
                "0  1 * * *  www-data  FOO=1 /x",
                "CRON_TZ=",
                "0 2 * * * root /y",
            ],
        };
        let jobs = file.jobs(CronKind::Cronie);
        let seen = jobs
            .iter()
            .map(|job| {
                let zone = job.zone.as_deref();
                (job.line, &*job.schedule, &*job.user, &*job.command, zone)
            })
            .collect::<Vec<_>>();
        assert_eq!(
            seen,
            [
                (2, "@reboot", "root", "echo \"a   b\"", None),
                (4, "0 1 * * *", "www-data", "FOO=1 /x", Some("Asia/Tokyo")),
                (6, "0 2 * * *", "root", "/y", None),
            ]
        );
    }
}
