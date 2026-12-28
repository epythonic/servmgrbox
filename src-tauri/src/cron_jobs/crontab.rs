//! Текст crontab: какие строки в нём — задачи и как изменить одну из них.
//!
//! Crontab правится на уровне байтов: в нём могут быть комментарии в любой
//! кодировке, и строка, которую приложение не трогает, должна вернуться
//! неизменной. Задача определяется содержимым своей строки, поэтому действие
//! не может попасть в другую строку, чем та, что видел пользователь.

use crate::cron_failure::{CronFailure, CronReason};
use crate::cron_schedule::{CronKind, CronTiming};
use crate::remote_write::sha256_hex;

/// Ставится перед задачей, чтобы отключить её, не удаляя из файла.
const DISABLED: &[u8] = b"# SERVMGRBOX_DISABLED ";
/// Та же отметка в прежнем написании: она осталась в таблицах на серверах.
const LEGACY_DISABLED: &[u8] = b"# SERVERBOX_DISABLED ";
/// Метки с идентификатором, которые прежние версии дописывали к задаче. Они
/// распознаются и скрываются из команды, но больше не записываются.
const ID_MARKS: [&[u8]; 2] = [b" # servmgrbox:", b" # serverbox:"];

/// Задача из crontab пользователя в том виде, в каком её показывает приложение.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UserJob {
    /// Идентификатор строки: её контрольная сумма и номер среди одинаковых.
    pub(super) id: String,
    pub(super) schedule: String,
    /// Команда как записана, со всеми внутренними пробелами. Байты не в
    /// UTF-8 показываются символами замены.
    pub(super) command: String,
    pub(super) enabled: bool,
    /// Пояс из `CRON_TZ`, стоящего выше задачи. Учитывает его только cronie.
    pub(super) zone: Option<String>,
}

/// Одно изменение crontab.
pub(super) enum Change<'a> {
    /// Дописать новую строку задачи.
    Add {
        line: &'a str,
    },
    /// Заменить задачу с этим идентификатором новой строкой.
    Replace {
        id: &'a str,
        line: &'a str,
    },
    Delete {
        id: &'a str,
    },
    Enable {
        id: &'a str,
    },
    Disable {
        id: &'a str,
    },
}

/// Почему изменение нельзя применить к crontab.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum EditError {
    /// Строки задачи в том виде, в каком её видел пользователь, больше нет.
    Gone,
    /// Изменение отклонено, причина внутри.
    Refused(CronFailure),
}

/// Строки crontab вместе с их переводами строки.
fn lines(crontab: &[u8]) -> impl Iterator<Item = &[u8]> {
    crontab.split_inclusive(|byte| *byte == b'\n')
}

/// Строка без завершающего перевода строки.
fn without_newline(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\n").unwrap_or(line)
}

/// Снимает отметку отключённой задачи. `None`, если отметки нет.
fn strip_disabled(line: &[u8]) -> Option<&[u8]> {
    let line = line.trim_ascii_start();
    line.strip_prefix(DISABLED)
        .or_else(|| line.strip_prefix(LEGACY_DISABLED))
}

/// Имя и значение переменной, если строка её задаёт. Пробелы вокруг `=` и
/// кавычки вокруг значения cron разрешает.
pub(super) fn assignment(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let line = line.trim_ascii();
    let end = line
        .iter()
        .position(|byte| *byte == b'=' || byte.is_ascii_whitespace())?;
    let (name, rest) = line.split_at(end);
    let value = rest.trim_ascii_start().strip_prefix(b"=")?.trim_ascii();
    if name.is_empty() || name.starts_with(b"#") {
        return None;
    }
    let unquoted = [b"\"", b"'"]
        .into_iter()
        .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote));
    Some((name, unquoted.unwrap_or(value)))
}

/// Делит строку задачи на расписание (пять полей или сокращение на `@`) и
/// остаток. Остаток возвращается точно как записан. `None` для комментариев,
/// переменных и строк, в которых после расписания ничего нет.
pub(super) fn split_job(line: &[u8]) -> Option<(String, &[u8])> {
    let mut rest = line.trim_ascii_start();
    if rest.is_empty() || rest[0] == b'#' || assignment(rest).is_some() {
        return None;
    }
    // Знак `-` перед расписанием понимает cronie.
    let mark = rest.strip_prefix(b"-").unwrap_or(rest);
    let count = if mark.starts_with(b"@") { 1 } else { 5 };
    let mut fields = Vec::with_capacity(count);
    for _ in 0..count {
        let end = rest.iter().position(u8::is_ascii_whitespace)?;
        fields.push(std::str::from_utf8(&rest[..end]).ok()?);
        rest = rest[end..].trim_ascii_start();
    }
    let command = rest.trim_ascii_end();
    if command.is_empty() {
        return None;
    }
    Some((fields.join(" "), command))
}

/// Убирает из конца команды метку, оставленную прежней версией. Обычный
/// комментарий пользователя меткой не считается.
fn without_id_mark(command: &[u8]) -> &[u8] {
    for mark in ID_MARKS {
        if let Some(position) = command
            .windows(mark.len())
            .rposition(|window| window == mark)
        {
            let id = &command[position + mark.len()..];
            if id.starts_with(b"user:") && !id.iter().any(u8::is_ascii_whitespace) {
                return command[..position].trim_ascii_end();
            }
        }
    }
    command
}

/// Разобранная строка задачи.
struct Parsed<'a> {
    schedule: String,
    command: &'a [u8],
    enabled: bool,
}

/// Разбирает строку crontab как задачу. `None`, если это не задача.
fn parse(line: &[u8]) -> Option<Parsed<'_>> {
    let line = without_newline(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let (enabled, body) = match strip_disabled(line) {
        Some(body) => (false, body),
        None => (true, line),
    };
    let (schedule, command) = split_job(body)?;
    Some(Parsed {
        schedule,
        command: without_id_mark(command),
        enabled,
    })
}

/// Идентификаторы всех строк по порядку: контрольная сумма строки и её номер
/// среди одинаковых. Строка, изменённая на сервере, получает новый
/// идентификатор, и действие, нацеленное на прежний, ничего не находит.
fn line_ids(crontab: &[u8]) -> Vec<String> {
    let mut seen = std::collections::HashMap::new();
    lines(crontab)
        .map(|line| {
            let sum = sha256_hex(without_newline(line));
            let occurrence = seen.entry(sum.clone()).or_insert(0usize);
            let id = format!("user:{sum}:{occurrence}");
            *occurrence += 1;
            id
        })
        .collect()
}

/// Задачи пользователя в порядке их следования в crontab.
pub(super) fn user_jobs(crontab: &[u8]) -> Vec<UserJob> {
    let mut zone = None;
    lines(crontab)
        .zip(line_ids(crontab))
        .filter_map(|(line, id)| {
            if let Some((b"CRON_TZ", value)) = assignment(line) {
                zone = (!value.is_empty()).then(|| String::from_utf8_lossy(value).to_string());
            }
            let parsed = parse(line)?;
            Some(UserJob {
                id,
                schedule: parsed.schedule,
                command: String::from_utf8_lossy(parsed.command).to_string(),
                enabled: parsed.enabled,
                zone: zone.clone(),
            })
        })
        .collect()
}

/// Собирает строку задачи. У команды обрезаются только края; всё внутри неё
/// записывается так, как введено.
pub(super) fn job_line(schedule: &str, command: &str, enabled: bool) -> String {
    let schedule = schedule.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = format!("{schedule} {}", command.trim());
    if enabled {
        line
    } else {
        format!("{}{line}", String::from_utf8_lossy(DISABLED))
    }
}

/// Применяет одно изменение и возвращает новый crontab. Все остальные строки
/// копируются байт в байт. Ошибка, если строки задачи в прежнем виде нет.
pub(super) fn apply(crontab: &[u8], change: &Change<'_>) -> Result<Vec<u8>, EditError> {
    let mut updated = Vec::with_capacity(crontab.len() + 128);
    let id = match change {
        Change::Add { line } => {
            updated.extend_from_slice(crontab);
            // Последняя строка без перевода строки иначе склеилась бы с новой.
            if !updated.is_empty() && !updated.ends_with(b"\n") {
                updated.push(b'\n');
            }
            updated.extend_from_slice(line.as_bytes());
            updated.push(b'\n');
            return Ok(updated);
        }
        Change::Replace { id, .. }
        | Change::Delete { id }
        | Change::Enable { id }
        | Change::Disable { id } => *id,
    };
    let mut found = false;
    for (line, line_id) in lines(crontab).zip(line_ids(crontab)) {
        if line_id != id || parse(line).is_none() {
            updated.extend_from_slice(line);
            continue;
        }
        found = true;
        let text = without_newline(line);
        match change {
            Change::Delete { .. } => {}
            Change::Replace { line: new, .. } => {
                if std::str::from_utf8(text).is_err() {
                    return Err(EditError::Refused(CronFailure::new(CronReason::NotText)));
                }
                updated.extend_from_slice(new.as_bytes());
                updated.push(b'\n');
            }
            Change::Disable { .. } => {
                if strip_disabled(text).is_none() {
                    updated.extend_from_slice(DISABLED);
                }
                updated.extend_from_slice(text);
                updated.push(b'\n');
            }
            Change::Enable { .. } => {
                updated.extend_from_slice(strip_disabled(text).unwrap_or(text));
                updated.push(b'\n');
            }
            Change::Add { .. } => unreachable!("handled before the loop"),
        }
    }
    if found {
        Ok(updated)
    } else {
        Err(EditError::Gone)
    }
}

/// Проверяет расписание для записи в `crontab`.
///
/// Если правится существующая задача и расписание в ней прежнее, оно не
/// проверяется: сервер его уже принял, и правка команды не должна упираться в
/// запись, которой не понимает приложение. О задаче, которой уже нет, сообщит
/// `apply`: ошибка в расписании только сбила бы с толку.
pub(super) fn check_schedule(
    crontab: &[u8],
    id: Option<&str>,
    schedule: &str,
    kind: CronKind,
) -> Result<(), EditError> {
    let Err(reason) = CronTiming::parse(schedule, kind) else {
        return Ok(());
    };
    let is_acceptable = id.is_some_and(|id| {
        user_jobs(crontab)
            .iter()
            .find(|job| job.id == id)
            .is_none_or(|job| job.schedule.split(' ').eq(schedule.split_whitespace()))
    });
    if is_acceptable {
        Ok(())
    } else {
        Err(EditError::Refused(reason.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Crontab как текст, для сравнения в проверках.
    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    /// Идентификатор задачи с такой командой.
    fn id_of(crontab: &[u8], command: &str) -> String {
        user_jobs(crontab)
            .into_iter()
            .find(|job| job.command == command)
            .unwrap_or_else(|| panic!("no job runs {command}"))
            .id
    }

    /// Команда задачи показывается в точности как записана.
    #[test]
    fn jobs_are_listed_with_their_command_exactly_as_written() {
        let crontab = b"# nightly\nMAILTO=ops@example.com\n\n0 1 * * * echo \"a   b\"  |  tee /tmp/x\n*/5  *\t* * *   /usr/bin/flock -n /run/x.lock  /opt/job\n@reboot /x\n@daily /usr/bin/backup --full --keep 7  --quiet\nA = b c d e f\n";
        let jobs = user_jobs(crontab);
        assert_eq!(jobs.len(), 4);
        assert_eq!(jobs[0].schedule, "0 1 * * *");
        assert_eq!(jobs[0].command, "echo \"a   b\"  |  tee /tmp/x");
        assert_eq!(jobs[1].schedule, "*/5 * * * *");
        assert_eq!(jobs[1].command, "/usr/bin/flock -n /run/x.lock  /opt/job");
        assert_eq!((&*jobs[2].schedule, &*jobs[2].command), ("@reboot", "/x"));
        assert_eq!(jobs[3].schedule, "@daily");
        assert_eq!(jobs[3].command, "/usr/bin/backup --full --keep 7  --quiet");
        assert!(jobs.iter().all(|job| job.enabled));
    }

    /// Отметки прежних версий приложения читаются и не показываются в команде.
    #[test]
    fn marks_from_older_versions_are_read_and_hidden() {
        for (id_mark, disabled) in [
            (" # servmgrbox:", "# SERVMGRBOX_DISABLED "),
            (" # serverbox:", "# SERVERBOX_DISABLED "),
        ] {
            let line = format!("0 1 * * * /backup{id_mark}user:42");
            let jobs = user_jobs(format!("{line}\n{disabled}{line}\n").as_bytes());
            assert_eq!(jobs.len(), 2);
            for (job, enabled) in jobs.iter().zip([true, false]) {
                assert_eq!(job.command, "/backup");
                assert_eq!(job.enabled, enabled);
            }
        }
        // Настоящий комментарий в конце команды меткой не считается.
        let jobs = user_jobs(b"0 1 * * * /backup # servmgrbox: keep this note\n");
        assert_eq!(jobs[0].command, "/backup # servmgrbox: keep this note");
    }

    /// Правка задачи убирает старую отметку и сохраняет пробелы внутри команды.
    #[test]
    fn editing_a_job_drops_the_old_mark_and_keeps_inner_spaces() {
        let crontab = b"0 1 * * * echo \"a   b\" # serverbox:user:42\n";
        let id = id_of(crontab, "echo \"a   b\"");
        let line = job_line("0  2 * * *", "  echo \"a   b\"  ", true);
        let updated = apply(
            crontab,
            &Change::Replace {
                id: &id,
                line: &line,
            },
        )
        .unwrap();
        assert_eq!(text(updated), "0 2 * * * echo \"a   b\"\n");
        assert_eq!(
            job_line("0 2 * * *", "/backup", false),
            "# SERVMGRBOX_DISABLED 0 2 * * * /backup"
        );
    }

    /// Действие находит свою задачу, даже если строки сдвинулись.
    #[test]
    fn an_action_follows_its_job_when_lines_shift() {
        let listed = b"0 1 * * * /first\n0 2 * * * /second\n";
        let id = id_of(listed, "/second");
        // После загрузки списка кто-то добавил строку в начало.
        let now = b"MAILTO=ops\n0 1 * * * /first\n0 2 * * * /second\n";
        let updated = apply(now, &Change::Delete { id: &id }).unwrap();
        assert_eq!(text(updated), "MAILTO=ops\n0 1 * * * /first\n");
    }

    /// Задача, изменённая на сервере, не трогается.
    #[test]
    fn a_job_changed_on_the_server_is_not_touched() {
        let listed = b"0 1 * * * /backup --fast\n0 2 * * * /other\n";
        let id = id_of(listed, "/backup --fast");
        let now = b"0 1 * * * /backup --full\n0 2 * * * /other\n";
        for change in [
            Change::Delete { id: &id },
            Change::Disable { id: &id },
            Change::Replace {
                id: &id,
                line: "0 3 * * * /x",
            },
        ] {
            assert_eq!(apply(now, &change).unwrap_err(), EditError::Gone);
        }
        assert!(apply(b"", &Change::Delete { id: &id }).is_err());
    }

    /// Две задачи с одной старой отметкой остаются разными задачами.
    #[test]
    fn two_jobs_sharing_an_old_mark_are_separate_jobs() {
        // Прежняя версия могла записать один идентификатор двум разным задачам.
        let crontab = b"0 1 * * * /first # servmgrbox:user:line:0\n0 2 * * * /second # servmgrbox:user:line:0\n";
        let jobs = user_jobs(crontab);
        assert_ne!(jobs[0].id, jobs[1].id);
        let updated = apply(crontab, &Change::Delete { id: &jobs[0].id }).unwrap();
        assert_eq!(
            text(updated),
            "0 2 * * * /second # servmgrbox:user:line:0\n"
        );
    }

    /// Одинаковые строки различаются по порядку.
    #[test]
    fn identical_lines_are_told_apart_by_position() {
        let crontab = b"0 1 * * * /same\n# note\n0 1 * * * /same\n";
        let jobs = user_jobs(crontab);
        assert_ne!(jobs[0].id, jobs[1].id);
        let updated = apply(crontab, &Change::Disable { id: &jobs[1].id }).unwrap();
        assert_eq!(
            text(updated),
            "0 1 * * * /same\n# note\n# SERVMGRBOX_DISABLED 0 1 * * * /same\n"
        );
    }

    /// Чужие строки сохраняют байты не в UTF-8.
    #[test]
    fn other_lines_keep_bytes_that_are_not_utf8() {
        // «# комментарий» в CP1251, затем задача, затем задача с CP1251 внутри.
        let mut crontab =
            b"# \xEA\xEE\xEC\xEC\xE5\xED\xF2\xE0\xF0\xE8\xE9\r\nPATH=/usr/bin\n".to_vec();
        crontab.extend_from_slice(b"0 1 * * * /backup\n0 2 * * * echo \xEF\xF0\xE8\xE2\xE5\xF2\n");
        let id = id_of(&crontab, "/backup");
        let updated = apply(
            &crontab,
            &Change::Replace {
                id: &id,
                line: "0 5 * * * /backup",
            },
        )
        .unwrap();
        let expected = [
            &b"# \xEA\xEE\xEC\xEC\xE5\xED\xF2\xE0\xF0\xE8\xE9\r\nPATH=/usr/bin\n"[..],
            b"0 5 * * * /backup\n0 2 * * * echo \xEF\xF0\xE8\xE2\xE5\xF2\n",
        ]
        .concat();
        assert_eq!(updated, expected);
        let added = apply(
            &crontab,
            &Change::Add {
                line: "0 6 * * * /new",
            },
        )
        .unwrap();
        assert!(added.starts_with(&crontab));
        assert!(added.ends_with(b"\n0 6 * * * /new\n"));
    }

    /// Задачу не в UTF-8 можно включить, отключить и удалить, но не изменить.
    #[test]
    fn a_job_that_is_not_utf8_can_be_toggled_and_deleted_but_not_edited() {
        let crontab = b"0 1 * * * /backup\n0 2 * * * echo \xEF\xF0\xE8\xE2\xE5\xF2\n";
        let id = user_jobs(crontab)[1].id.clone();
        let error = apply(
            crontab,
            &Change::Replace {
                id: &id,
                line: "0 3 * * * /x",
            },
        )
        .unwrap_err();
        let EditError::Refused(error) = error else {
            panic!("expected a refusal, got {error:?}");
        };
        assert_eq!(error.reason, CronReason::NotText);
        let disabled = apply(crontab, &Change::Disable { id: &id }).unwrap();
        assert_eq!(
            disabled,
            b"0 1 * * * /backup\n# SERVMGRBOX_DISABLED 0 2 * * * echo \xEF\xF0\xE8\xE2\xE5\xF2\n"
        );
        let id = user_jobs(&disabled)[1].id.clone();
        assert_eq!(
            apply(&disabled, &Change::Enable { id: &id }).unwrap(),
            crontab
        );
        assert_eq!(
            apply(&disabled, &Change::Delete { id: &id }).unwrap(),
            b"0 1 * * * /backup\n"
        );
    }

    /// Новая задача начинается с новой строки, даже если crontab не кончается переводом строки.
    #[test]
    fn adding_to_a_crontab_without_a_final_newline_starts_a_new_line() {
        let updated = apply(
            b"0 1 * * * /backup",
            &Change::Add {
                line: "0 2 * * * /new",
            },
        )
        .unwrap();
        assert_eq!(text(updated), "0 1 * * * /backup\n0 2 * * * /new\n");
        let first = apply(
            b"",
            &Change::Add {
                line: "0 2 * * * /new",
            },
        )
        .unwrap();
        assert_eq!(text(first), "0 2 * * * /new\n");
    }

    /// Отключение и включение возвращают ту же строку.
    #[test]
    fn disabling_and_enabling_brings_back_the_same_line() {
        let crontab = b"0 1 * * * echo \"a   b\"\n";
        let id = id_of(crontab, "echo \"a   b\"");
        let disabled = apply(crontab, &Change::Disable { id: &id }).unwrap();
        let jobs = user_jobs(&disabled);
        assert!(!jobs[0].enabled);
        assert_eq!(jobs[0].command, "echo \"a   b\"");
        let enabled = apply(&disabled, &Change::Enable { id: &jobs[0].id }).unwrap();
        assert_eq!(enabled, crontab);
        // Комментарий и переменная никогда не совпадают с задачей.
        let ids = line_ids(b"# note\nMAILTO=x\n");
        assert!(apply(b"# note\nMAILTO=x\n", &Change::Delete { id: &ids[0] }).is_err());
    }

    /// Новое расписание проверяется, а прежнее при правке команды — нет.
    #[test]
    fn an_unchanged_schedule_is_not_checked() {
        let crontab = b"0 0 ? *  5-1 /odd\n0 1 * * * /plain\n";
        let odd = id_of(crontab, "/odd");
        let check = |id, schedule| check_schedule(crontab, id, schedule, CronKind::Debian);
        assert_eq!(check(None, "0 0 * * 0"), Ok(()));
        assert_eq!(check(Some(odd.as_str()), " 0 0 ?  * 5-1"), Ok(()));
        assert_eq!(check(Some(&odd), "0 0 * * 7"), Ok(()));
        // О пропавшей задаче сообщит `apply`.
        assert_eq!(check(Some("user:gone"), "0 0 ? * 5-1"), Ok(()));
        assert!(check_schedule(crontab, None, "0 0 * * 7", CronKind::BusyBox).is_err());
        for (id, schedule) in [
            (None, "0 0 ? * 5-1"),
            (Some(odd.as_str()), "0 1 ? * 5-1"),
            (Some(&id_of(crontab, "/plain")), "0 0 ? * 5-1"),
        ] {
            assert!(
                matches!(check(id, schedule), Err(EditError::Refused(_))),
                "{id:?} {schedule}"
            );
        }
    }
}
