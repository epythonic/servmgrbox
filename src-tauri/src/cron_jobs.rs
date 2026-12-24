//! Раздел «Cron»: список задач и изменение crontab подключённого пользователя.
//!
//! Crontab правится на уровне байтов: в нём могут быть комментарии в любой
//! кодировке, и строка, которую приложение не трогает, должна вернуться
//! неизменной. Задача определяется содержимым своей строки, поэтому действие
//! не может попасть в другую строку, чем та, что видел пользователь.
//!
//! Запись идёт через `scripts/replace_crontab.sh`: скрипт ставит новый
//! crontab, только если текущий остался таким, каким был прочитан.

use crate::cron_schedule::{CronKind, CronSchedule};
use crate::models::{CronJob, CronJobInput, CronWriteResult};
use crate::remote_write::{sha256_hex, Remote as _, SshRemote};
use crate::ssh::{sanitize_remote_message, with_client, RawOutput, SshClient, COMMAND_TIMEOUT};
use crate::storage::Store;
use chrono::{DateTime, FixedOffset};
use std::io::Write;
use std::path::PathBuf;
use uuid::Uuid;

/// Скрипт установки crontab. Тот же файл запускают сценарии в
/// `scripts/remote-writes/`.
const INSTALL_SCRIPT: &str = include_str!("scripts/replace_crontab.sh");
/// Скрипт, который сообщает часы сервера, вид программы cron и системные файлы.
/// Тот же файл запускают сценарии в `scripts/remote-writes/`.
const LISTING_SCRIPT: &str = include_str!("scripts/cron_listing.sh");
/// Предел вывода `LISTING_SCRIPT`.
const LISTING_LIMIT_BYTES: usize = 4 * 1024 * 1024;
/// Предел размера crontab. Обрезанный crontab править нельзя.
const CRONTAB_LIMIT_BYTES: usize = 1024 * 1024;
/// Ставится перед задачей, чтобы отключить её, не удаляя из файла.
const DISABLED: &[u8] = b"# SERVMGRBOX_DISABLED ";
/// Та же отметка в написании Serverbox, проекта-предка.
const LEGACY_DISABLED: &[u8] = b"# SERVERBOX_DISABLED ";
/// Метки с идентификатором, которые прежние версии дописывали к задаче. Они
/// распознаются и скрываются из команды, но больше не записываются.
const ID_MARKS: [&[u8]; 2] = [b" # servmgrbox:", b" # serverbox:"];
/// Задача из crontab пользователя в том виде, в каком её показывает приложение.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UserJob {
    /// Идентификатор строки: её контрольная сумма и номер среди одинаковых.
    id: String,
    schedule: String,
    /// Команда как записана, со всеми внутренними пробелами. Байты не в
    /// UTF-8 показываются символами замены.
    command: String,
    enabled: bool,
}

/// Одно изменение crontab.
enum Change<'a> {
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

/// Удалось ли поставить новый crontab.
#[derive(Debug, PartialEq, Eq)]
enum Install {
    Written,
    /// Crontab не тот, что был прочитан мгновение назад; ничего не записано.
    Changed,
}

/// Почему изменение нельзя применить к crontab.
#[derive(Debug, PartialEq, Eq)]
enum EditError {
    /// Строки задачи в том виде, в каком её видел пользователь, больше нет.
    Gone,
    /// Изменение отклонено; текст объясняет пользователю причину.
    Refused(String),
}

/// Превращает текущий crontab в новый или объясняет, почему это невозможно.
type CrontabEdit<'a> = dyn Fn(&[u8]) -> Result<Vec<u8>, EditError> + 'a;

/// Разбирает ответ сервера на `crontab -l`.
///
/// `Ok(None)` означает, что crontab у пользователя нет, и только если сервер
/// сказал именно это. Любой другой сбой — ошибка: принять его за «пусто»
/// значило бы стереть все задачи следующей записью.
fn listing(output: &RawOutput) -> Result<Option<Vec<u8>>, String> {
    if output.truncated {
        return Err("The crontab is too large to edit safely from the app".to_string());
    }
    if output.exit_code == 0 {
        return Ok(Some(output.stdout.clone()));
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let said = said.trim();
    if output.stdout.is_empty() && says_no_crontab(said) {
        return Ok(None);
    }
    let said = sanitize_remote_message(said);
    Err(if said.is_empty() {
        format!(
            "Could not read the crontab: the server answered with exit status {} and no message. Nothing was changed.",
            output.exit_code
        )
    } else {
        format!("Could not read the crontab, so nothing was changed. The server said: {said}")
    })
}

/// Узнаёт ответы, означающие «у пользователя ещё нет crontab».
///
/// Vixie cron и cronie печатают `no crontab for USER`, BusyBox печатает
/// `crontab: can't open 'USER': No such file or directory`. По коду выхода
/// это не отличить: BusyBox возвращает 1 и при сломанном каталоге заданий.
fn says_no_crontab(message: &str) -> bool {
    if message.contains('\n') {
        return false;
    }
    let message = message.strip_prefix("crontab: ").unwrap_or(message);
    message.starts_with("no crontab for ")
        || (message.starts_with("can't open '")
            && message.ends_with("': No such file or directory"))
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

/// Делит строку задачи на пять полей расписания и остаток. Остаток
/// возвращается точно как записан. `None` для комментариев, переменных и
/// строк, которые не являются задачей из пяти полей.
fn split_job(line: &[u8]) -> Option<(String, &[u8])> {
    let mut rest = line.trim_ascii_start();
    if rest.is_empty() || rest[0] == b'#' {
        return None;
    }
    // `NAME=value` задаёт переменную, это не задача.
    if rest.contains(&b'=') && !rest.iter().any(u8::is_ascii_whitespace) {
        return None;
    }
    let mut fields = Vec::with_capacity(5);
    for _ in 0..5 {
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
fn user_jobs(crontab: &[u8]) -> Vec<UserJob> {
    lines(crontab)
        .zip(line_ids(crontab))
        .filter_map(|(line, id)| {
            let parsed = parse(line)?;
            Some(UserJob {
                id,
                schedule: parsed.schedule,
                command: String::from_utf8_lossy(parsed.command).to_string(),
                enabled: parsed.enabled,
            })
        })
        .collect()
}

/// Собирает строку задачи. У команды обрезаются только края; всё внутри неё
/// записывается так, как введено.
fn job_line(schedule: &str, command: &str, enabled: bool) -> String {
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
fn apply(crontab: &[u8], change: &Change<'_>) -> Result<Vec<u8>, EditError> {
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
                    return Err(EditError::Refused("This job contains bytes that are not UTF-8 text, so editing it here would damage it. It can still be enabled, disabled or deleted; edit it in the terminal with crontab -e.".to_string()));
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

/// Читает код выхода `scripts/replace_crontab.sh`. Успехом считается только
/// код 0 вместе со словом, которое печатает скрипт.
fn interpret_install(status: i32, stdout: &str, stderr: &str) -> Result<Install, String> {
    let said = sanitize_remote_message(stderr.trim());
    let with = |text: &str| {
        if said.is_empty() {
            text.to_string()
        } else {
            format!("{text} The server said: {said}")
        }
    };
    match (status, stdout.trim()) {
        (0, "written") => Ok(Install::Written),
        (10, _) => Ok(Install::Changed),
        (11, _) => Err(with(
            "The server is missing a program needed to change the crontab safely.",
        )),
        (12, _) => Err(with(
            "The new crontab did not arrive whole, so nothing was changed.",
        )),
        (16, _) => Err(with(
            "The server did not accept the new crontab, so nothing was changed.",
        )),
        (14, _) => Err(with(
            "Installing the new crontab failed and the previous one was put back.",
        )),
        (15, backup) => Err(with(&format!(
            "Installing the new crontab failed and the previous one could not be put back. A copy of it is on the server at {}.",
            sanitize_remote_message(backup)
        ))),
        (2, "") => {
            Err("The server could not run the crontab script, so nothing was changed.".to_string())
        }
        _ => Err(with("The connection dropped or the server gave no clear answer while the crontab was being installed, so it is not known whether it changed. Refresh the list to check.")),
    }
}

/// Мог ли скрипт с таким кодом выхода оставить на сервере файлы, которые
/// нельзя удалять: копию прежнего crontab (15) или работу, исход которой
/// неизвестен.
fn leaves_a_copy(status: i32) -> bool {
    !matches!(status, 0 | 2 | 10 | 11 | 12 | 14 | 16)
}

/// Проверяет расписание для записи в `crontab`.
///
/// Если правится существующая задача и расписание в ней прежнее, оно не
/// проверяется: сервер его уже принял, и правка команды не должна упираться в
/// запись, которой не понимает приложение. О задаче, которой уже нет, сообщит
/// `apply`: ошибка в расписании только сбила бы с толку.
fn check_schedule(
    crontab: &[u8],
    id: Option<&str>,
    schedule: &str,
    kind: CronKind,
) -> Result<(), EditError> {
    let Err(reason) = CronSchedule::parse(schedule, kind) else {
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
        Err(EditError::Refused(reason))
    }
}

/// Что сервер сообщил о своём cron.
struct ServerCron<'a> {
    /// Часы сервера. `None`, если их не удалось прочитать.
    now: Option<DateTime<FixedOffset>>,
    kind: CronKind,
    /// Строки системных файлов: имя файла, табуляция, текст.
    files: &'a str,
}

/// Время следующего запуска в формате RFC 3339 по часам сервера. `None`, если
/// часы неизвестны, расписание не понято или никогда не наступит. Только для
/// показа: расписание исполняет сам cron.
///
/// Смещение пояса берётся текущее, поэтому после перевода часов прогноз может
/// ошибиться на час.
fn next_cron_run(schedule: &str, server: &ServerCron<'_>) -> Option<String> {
    let now = server.now?;
    CronSchedule::parse(schedule, server.kind)
        .ok()?
        .next_after(now.naive_local())?
        .and_local_timezone(*now.offset())
        .single()
        .map(|time| time.to_rfc3339())
}

/// Читает ответ `LISTING_SCRIPT`.
fn parse_listing(text: &str) -> ServerCron<'_> {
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
fn human_cron(value: &str) -> String {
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

/// Crontab подключённого пользователя байт в байт, или `None`, если сервер
/// сообщил, что его нет. Любой другой сбой чтения — ошибка.
fn read_user_crontab(client: &mut SshClient) -> Result<Option<Vec<u8>>, String> {
    let output = client.exec_raw(
        // `env`, а не присваивание переменной: строку должна понять и
        // оболочка входа csh.
        "env LC_ALL=C crontab -l",
        None,
        Some(CRONTAB_LIMIT_BYTES),
        COMMAND_TIMEOUT,
        true,
    )?;
    listing(&output)
}

/// Временный файл, в который загружается новый crontab.
struct StagedCrontab {
    /// Путь файла на сервере.
    path: PathBuf,
    /// Закрытый каталог в `/tmp`, если файл лежит в нём, а не в домашнем
    /// каталоге. Его надо удалить вместе с файлом.
    dir: Option<PathBuf>,
    /// Открытый для записи файл.
    writer: Box<dyn Write>,
}

/// Создаёт файл для нового crontab, доступный только владельцу.
///
/// Обычное место — домашний каталог. Если в него нельзя писать (служебный
/// пользователь без дома или с домом только для чтения), файл кладётся в
/// закрытый каталог внутри `/tmp`: прямо в `/tmp` скрипт создавал бы рядом
/// рабочие файлы с предсказуемыми именами, и другой пользователь мог бы
/// подставить на их место ссылки.
fn stage_crontab(remote: &mut SshRemote<'_>) -> Result<StagedCrontab, String> {
    let name = format!(".servmgrbox-crontab-{}.tmp", Uuid::new_v4());
    let in_home = remote.home().and_then(|home| {
        let path = home.join(&name);
        remote.create_private(&path).map(|writer| (path, writer))
    });
    let home_error = match in_home {
        Ok((path, writer)) => {
            return Ok(StagedCrontab {
                path,
                dir: None,
                writer,
            });
        }
        Err(error) => error,
    };
    let dir = PathBuf::from(format!("/tmp/.servmgrbox-{}", Uuid::new_v4()));
    if remote.create_private_dir(&dir).is_err() {
        return Err(home_error);
    }
    if !remote.is_private_dir(&dir) {
        remote.remove_dir(&dir);
        return Err(home_error);
    }
    let path = dir.join(name);
    match remote.create_private(&path) {
        Ok(writer) => Ok(StagedCrontab {
            path,
            dir: Some(dir),
            writer,
        }),
        Err(_) => {
            remote.remove_dir(&dir);
            Err(home_error)
        }
    }
}

/// Читает crontab, применяет к нему `edit` и ставит результат, если crontab
/// не изменился на сервере за это время.
///
/// Новый crontab загружается во временный файл в домашнем каталоге, доступный
/// только владельцу. При отмене до запуска скрипта файл удаляется; сам скрипт
/// выполняется до конца.
fn change_user_crontab(
    client: &mut SshClient,
    edit: &CrontabEdit<'_>,
) -> Result<CronWriteResult, String> {
    let current = read_user_crontab(client)?;
    let updated = match edit(current.as_deref().unwrap_or_default()) {
        Ok(updated) => updated,
        Err(EditError::Gone) => return Ok(CronWriteResult::Gone),
        Err(EditError::Refused(message)) => return Err(message),
    };
    let expect = match &current {
        Some(bytes) => sha256_hex(bytes),
        None => "absent".to_string(),
    };
    let verify = format!("sha256:{}", sha256_hex(&updated));

    let mut remote = SshRemote::new(client)?;
    let StagedCrontab {
        path: staging,
        dir: staging_dir,
        mut writer,
    } = stage_crontab(&mut remote)?;
    let uploaded = writer
        .write_all(&updated)
        .and_then(|()| writer.flush())
        .map_err(|error| format!("Could not upload the new crontab: {error}"));
    drop(writer);
    if let Err(error) = uploaded.and_then(|()| remote.check_cancelled()) {
        remote.remove(&staging);
        if let Some(dir) = &staging_dir {
            remote.remove_dir(dir);
        }
        return Err(error);
    }
    let staging_argument = staging.to_string_lossy().to_string();
    // С этого места установка идёт до конца: вызывающий должен получить её
    // настоящий результат, даже если пользователь нажал отмену.
    remote.begin_commit();
    let (status, stdout, stderr) = remote
        .run_script(INSTALL_SCRIPT, &[&staging_argument, &expect, &verify])
        .map_err(|error| {
            format!("The connection dropped while the crontab was being installed, so it is not known whether it changed. Refresh the list to check. ({error})")
        })?;
    let installed = interpret_install(status, &stdout, &stderr);
    if !leaves_a_copy(status) {
        // Скрипт убирает за собой сам; повтор нужен, если он не запускался
        // или ему не хватило программ.
        remote.remove(&staging);
    }
    if let Some(dir) = &staging_dir {
        // Непустой каталог не удалится: в нём осталась копия прежнего crontab.
        remote.remove_dir(dir);
    }
    Ok(match installed? {
        Install::Written => CronWriteResult::Done,
        Install::Changed => CronWriteResult::Changed,
    })
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ сервера на `crontab -l`.
    fn output(exit_code: i32, stdout: &[u8], stderr: &str) -> RawOutput {
        RawOutput {
            stdout: stdout.to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            exit_code,
            truncated: false,
        }
    }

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

    /// Прочитанный crontab возвращается без изменений.
    #[test]
    fn a_readable_crontab_is_returned_as_is() {
        let raw = b"MAILTO=ops\n# \xEA\xEE\xEC\xEC\xE5\xED\xF2\n0 1 * * * /backup\n";
        assert_eq!(listing(&output(0, raw, "")).unwrap().unwrap(), raw);
        assert_eq!(listing(&output(0, b"", "")).unwrap().unwrap(), b"");
    }

    /// Только известные ответы `crontab -l` означают, что crontab нет.
    #[test]
    fn only_the_known_replies_mean_there_is_no_crontab() {
        for reply in [
            "no crontab for root\n",
            "crontab: no crontab for deploy\n",
            "crontab: can't open 'root': No such file or directory\n",
        ] {
            assert_eq!(listing(&output(1, b"", reply)).unwrap(), None, "{reply}");
        }
    }

    /// Любой другой сбой чтения — ошибка, а не пустой crontab.
    #[test]
    fn any_other_failure_to_read_is_an_error_not_an_empty_crontab() {
        for (code, reply) in [
            (1, "crontab: must be suid to work properly\n"),
            (1, "crontab: can't change directory to '/var/spool/cron/crontabs': No such file or directory\n"),
            (1, ""),
            (127, "sh: crontab: not found\n"),
            (1, "You (deploy) are not allowed to use this program (crontab)\n"),
            (255, "no crontab for root\nand something else\n"),
        ] {
            let error = listing(&output(code, b"", reply)).unwrap_err();
            assert!(error.contains("Could not read the crontab"), "{reply}: {error}");
        }
        // Вывод вместе со сбоем тоже не означает «crontab нет».
        assert!(listing(&output(1, b"0 1 * * * /x\n", "no crontab for root\n")).is_err());
    }

    /// Crontab, обрезанный пределом вывода, не принимается: запись стёрла бы его хвост.
    #[test]
    fn a_crontab_cut_off_by_the_output_limit_is_refused() {
        let mut cut = output(0, b"0 1 * * * /backup\n", "");
        cut.truncated = true;
        assert!(listing(&cut).unwrap_err().contains("too large"));
    }

    /// Команда задачи показывается в точности как записана.
    #[test]
    fn jobs_are_listed_with_their_command_exactly_as_written() {
        let crontab = b"# nightly\nMAILTO=ops@example.com\n\n0 1 * * * echo \"a   b\"  |  tee /tmp/x\n*/5  *\t* * *   /usr/bin/flock -n /run/x.lock  /opt/job\n@reboot /skipped\n";
        let jobs = user_jobs(crontab);
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].schedule, "0 1 * * *");
        assert_eq!(jobs[0].command, "echo \"a   b\"  |  tee /tmp/x");
        assert_eq!(jobs[1].schedule, "*/5 * * * *");
        assert_eq!(jobs[1].command, "/usr/bin/flock -n /run/x.lock  /opt/job");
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
        assert!(error.contains("not UTF-8"), "{error}");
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

    /// Ответ скрипта установки crontab читается строго: неизвестное не считается успехом.
    #[test]
    fn the_install_script_status_is_read_strictly() {
        assert_eq!(interpret_install(0, "written\n", ""), Ok(Install::Written));
        assert_eq!(interpret_install(10, "", ""), Ok(Install::Changed));
        assert!(interpret_install(0, "", "")
            .unwrap_err()
            .contains("not known"));
        assert!(interpret_install(16, "", "bad minute\n")
            .unwrap_err()
            .contains("bad minute"));
        assert!(interpret_install(15, "/home/a/.x.cur\n", "")
            .unwrap_err()
            .contains("/home/a/.x.cur"));
        assert!(interpret_install(137, "written", "")
            .unwrap_err()
            .contains("not known"));
    }

    /// Новое расписание проверяется, а прежнее при правке команды — нет.
    #[test]
    fn an_unchanged_schedule_is_not_checked() {
        let crontab = b"0 0 ? *  5-1 /odd\n0 1 * * * /plain\n";
        let odd = id_of(crontab, "/odd");
        let check = |id, schedule| check_schedule(crontab, id, schedule, CronKind::Standard);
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

/// Сквозные тесты на настоящем sshd; как их запускать, описано в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::remote_write::live_tests::sh;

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
