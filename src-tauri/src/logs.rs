//! Раздел «Журналы»: откуда читать журнал, чьими правами и какой командой, и
//! список файлов в `/var/log`.
//!
//! Источник и права выясняет проба, которая ничего не меняет; само чтение ведёт
//! `log_stream.rs`.

use crate::compose_target::{
    compose_command, find_program, is_project_name, running_sources, ComposeSource,
};
use crate::container_runtime;
use crate::journal_access;
use crate::log_failure::{LogFailure, LogReason};
use crate::models::{
    LogFile, LogFiles, LogLevel, LogOrigin, LogPeriod, LogRequest, LogSource, ServerProfile,
};
use crate::ssh::{
    command_error, quote_shell, validate_unit_name, with_client, ContainerRuntime, SshClient,
    COMMAND_TIMEOUT,
};
use crate::storage::Store;
use crate::sudo::{self, RootAccess};
use crate::AppError;

/// Узнаёт источник системного журнала и доступность файла.
const SOURCE_SCRIPT: &str = include_str!("scripts/log_source.sh");
/// Последние строки памяти `syslogd` из BusyBox.
const BUFFER_SCRIPT: &str = include_str!("scripts/log_buffer.sh");
/// Чтение файла внутри контейнера.
const CONTAINER_FILE_SCRIPT: &str = include_str!("scripts/log_container_file.sh");
/// Список файлов журналов.
const FILES_SCRIPT: &str = include_str!("scripts/log_files.sh");
/// Предел ответа пробы: одна строка с путём.
const SOURCE_LIMIT_BYTES: usize = 64 * 1024;
/// Предел списка файлов.
const FILES_LIMIT_BYTES: usize = 4 * 1024 * 1024;
/// Сколько файлов показывать.
const FILE_COUNT: &str = "500";
/// Больше последних строк не запрашивается.
const MAX_LINES: u32 = 5000;
/// Начало сегодняшнего дня по часам сервера в записи, понятной Docker и Podman.
const TODAY: &str =
    r#""$(date '+%Y-%m-%dT00:00:00%z' | sed 's/\([+-][0-9][0-9]\)\([0-9][0-9]\)$/\1:\2/')""#;

/// Готовое к запуску чтение журнала.
pub(crate) struct Reading {
    /// Команда, которая не заканчивается сама.
    pub command: String,
    /// Права root, если без них журнал не прочитать.
    pub root: Option<RootAccess>,
    /// Что именно будет показано.
    pub origin: LogOrigin,
    /// Видны только записи пользователя соединения.
    pub partial: bool,
}

/// Ответ пробы `log_source.sh`.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    Journal {
        full: bool,
    },
    /// Память `syslogd`; `whole` — `logread` отдаёт её только целиком.
    Buffer {
        whole: bool,
    },
    Readable(String),
    Denied,
    /// Не файл.
    Other,
    Missing,
    /// Системного журнала нет.
    Nothing,
}

impl Found {
    /// Разбирает строку ответа; `None` — ответа нет или он незнаком.
    fn parse(answer: &str) -> Option<Self> {
        let answer = answer.trim_end_matches('\n');
        let (word, rest) = answer.split_once(' ').unwrap_or((answer, ""));
        Some(match word {
            "journal" => Self::Journal {
                full: journal_access::is_full(rest),
            },
            "buffer" => Self::Buffer {
                whole: rest == "whole",
            },
            "readable" => Self::Readable(rest.to_string()),
            "denied" => Self::Denied,
            "other" => Self::Other,
            "missing" => Self::Missing,
            "none" => Self::Nothing,
            _ => return None,
        })
    }

    /// Может ли root найти больше.
    fn is_better_as_root(&self) -> bool {
        matches!(
            self,
            Self::Journal { full: false } | Self::Denied | Self::Nothing
        )
    }
}

/// Отказ без слов сервера в виде ошибки бэкенда.
fn refused(reason: LogReason) -> AppError {
    LogFailure::new(reason, "").into()
}

/// Запуск скрипта из текста с этими аргументами в другой оболочке.
fn script_call(script: &str, arguments: &[&str]) -> String {
    let mut call = format!("-c {} sh", quote_shell(script));
    for argument in arguments {
        call.push(' ');
        call.push_str(&quote_shell(argument));
    }
    call
}

/// Выясняет, откуда и чьими правами читать этот журнал. Ничего не меняет. Ошибка —
/// `LogFailure` или сбой связи.
pub(crate) fn prepare(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &LogRequest,
) -> Result<Reading, AppError> {
    let lines = request.lines.clamp(1, MAX_LINES);
    match &request.source {
        LogSource::System => {
            let found = locate(client, profile, store, &["system"])?;
            local(found, request, None, lines)
        }
        LogSource::Service { name } => {
            validate_unit_name(name).map_err(|_| refused(LogReason::BadName))?;
            let found = locate(client, profile, store, &["system"])?;
            // Память и файл syslogd записей по службам не различают.
            if !matches!(found.0, Found::Journal { .. }) {
                return Err(refused(LogReason::NoSystemLog));
            }
            local(found, request, Some(name), lines)
        }
        LogSource::File {
            path,
            container: None,
        } => {
            check_path(path)?;
            let found = locate(client, profile, store, &["file", path])?;
            local(found, request, None, lines)
        }
        LogSource::File {
            path,
            container: Some(name),
        } => {
            check_path(path)?;
            container_file(client, profile, store, (name, path), lines)
        }
        LogSource::Container { name } => {
            let runtime = runtime_of(client)?;
            container_state(client, profile, store, &runtime, name)?;
            let command = format!(
                "exec {} logs --follow --tail {lines}{} {}",
                runtime.program,
                since_argument(request.since),
                quote_shell(name)
            );
            through_runtime(client, profile, store, &runtime, command)
        }
        LogSource::Compose { project, service } => {
            let mut arguments = format!(
                "logs --follow --tail {lines}{}",
                since_argument(request.since)
            );
            if let Some(service) = service {
                check_name(service)?;
                arguments.push_str(&format!(" {}", quote_shell(service)));
            }
            let runtime = runtime_of(client)?;
            let command = project_command(client, profile, store, &runtime, project, &arguments)?;
            through_runtime(client, profile, store, &runtime, command)
        }
    }
}

/// Спрашивает пробу от пользователя соединения, а если root увидит больше и он
/// доступен — ещё раз от root. Причина, по которой root нет, возвращается только
/// когда он нужен.
fn locate(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    arguments: &[&str],
) -> Result<(Found, Option<RootAccess>, Option<LogFailure>), AppError> {
    let script = format!("{}\n{SOURCE_SCRIPT}", journal_access::SCRIPT);
    let read = |answer: String| {
        Found::parse(&answer)
            .ok_or_else(|| AppError::from(LogFailure::new(LogReason::NotStarted, &answer)))
    };
    let found = read(client.exec_posix_script_bounded(&script, arguments, SOURCE_LIMIT_BYTES)?)?;
    if !found.is_better_as_root() {
        return Ok((found, None, None));
    }
    let root = match sudo::root_or_gap(client, profile, store)? {
        Ok(root) => root,
        Err(gap) => return Ok((found, None, Some(LogFailure::without_root(gap)))),
    };
    let found = read(sudo::execute_privileged_posix_script_bounded(
        client,
        profile,
        store,
        &script,
        arguments,
        SOURCE_LIMIT_BYTES,
    )?)?;
    Ok((found, Some(root), None))
}

/// Чтение журнала самого сервера по ответу пробы.
fn local(
    (found, root, gap): (Found, Option<RootAccess>, Option<LogFailure>),
    request: &LogRequest,
    service: Option<&str>,
    lines: u32,
) -> Result<Reading, AppError> {
    let (command, origin) = match &found {
        Found::Journal { .. } => (journal_command(request, service, lines), LogOrigin::Journal),
        Found::Buffer { whole: false } => {
            (format!("exec logread -l {lines} -f"), LogOrigin::Buffer)
        }
        Found::Buffer { whole: true } => (
            format!(
                "exec sh {}",
                script_call(BUFFER_SCRIPT, &[&lines.to_string()])
            ),
            LogOrigin::Buffer,
        ),
        Found::Readable(path) => (
            format!("exec tail -n {lines} -F -- {}", quote_shell(path)),
            LogOrigin::File { path: path.clone() },
        ),
        Found::Denied => {
            return Err(gap
                .unwrap_or_else(|| LogFailure::new(LogReason::NeedsRoot, ""))
                .into())
        }
        Found::Other => return Err(refused(LogReason::NotAFile)),
        Found::Missing => return Err(refused(LogReason::NotFound)),
        Found::Nothing => return Err(refused(LogReason::NoSystemLog)),
    };
    Ok(Reading {
        command,
        root,
        origin,
        partial: found == Found::Journal { full: false },
    })
}

/// Команда чтения журнала systemd. `-q` убирает строки, которые journalctl пишет от
/// себя.
fn journal_command(request: &LogRequest, service: Option<&str>, lines: u32) -> String {
    let mut command = format!("exec journalctl -q -f -n {lines} --no-pager -o short-iso");
    if let Some(service) = service {
        command.push_str(&format!(" -u {}", quote_shell(service)));
    }
    match request.since {
        Some(LogPeriod::Hour) => command.push_str(" --since '1 hour ago'"),
        Some(LogPeriod::Today) => command.push_str(" --since today"),
        None => {}
    }
    match request.level {
        Some(LogLevel::Error) => command.push_str(" -p err"),
        Some(LogLevel::Warning) => command.push_str(" -p warning"),
        None => {}
    }
    command
}

/// Начальное время для Docker, Podman и Compose.
fn since_argument(since: Option<LogPeriod>) -> String {
    match since {
        Some(LogPeriod::Hour) => " --since 1h".to_string(),
        Some(LogPeriod::Today) => format!(" --since {TODAY}"),
        None => String::new(),
    }
}

/// Путь к файлу абсолютный и занимает одну строку.
fn check_path(path: &str) -> Result<(), AppError> {
    if !path.starts_with('/') || path.contains(['\n', '\r', '\0']) {
        return Err(refused(LogReason::BadPath));
    }
    Ok(())
}

/// Имя контейнера или службы Compose: буквы, цифры, `_`, `-` и `.`, начинается с
/// буквы или цифры, иначе программа приняла бы его за ключ.
fn check_name(name: &str) -> Result<(), AppError> {
    let known = |letter: char| letter.is_ascii_alphanumeric() || "_-.".contains(letter);
    if name.starts_with(|letter: char| letter.is_ascii_alphanumeric() || letter == '_')
        && name.chars().all(known)
    {
        Ok(())
    } else {
        Err(refused(LogReason::BadName))
    }
}

/// Среда контейнеров сервера.
fn runtime_of(client: &mut SshClient) -> Result<ContainerRuntime, AppError> {
    container_runtime::find(client)?
        .map_err(|words| LogFailure::new(LogReason::NoRuntime, &words).into())
}

/// Работает ли контейнер. Отказ — контейнера нет или среда не отвечает.
fn container_state(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    name: &str,
) -> Result<bool, AppError> {
    check_name(name)?;
    let mut ask = |command: String| {
        container_runtime::run(
            client,
            profile,
            store,
            runtime,
            &command,
            Some(SOURCE_LIMIT_BYTES),
            COMMAND_TIMEOUT,
        )
    };
    let state = ask(format!(
        "{} inspect --type container --format {} {}",
        runtime.program,
        quote_shell("{{.State.Running}}"),
        quote_shell(name)
    ))?;
    if state.exit_code == 0 {
        return Ok(state.stdout.trim() == "true");
    }
    // Контейнера нет или не отвечает сама программа: слова её для этого не
    // разбираются.
    let listed = ask(format!("{} ps -q >/dev/null", runtime.program))?;
    Err(if listed.exit_code == 0 {
        refused(LogReason::NotFound)
    } else {
        LogFailure::new(LogReason::NoRuntime, &command_error(&listed)).into()
    })
}

/// Чтение через среду контейнеров, при нужде от root.
fn through_runtime(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    command: String,
) -> Result<Reading, AppError> {
    let root = if runtime.as_root {
        let access = sudo::root_or_gap(client, profile, store)?;
        Some(access.map_err(|gap| AppError::from(LogFailure::without_root(gap)))?)
    } else {
        None
    };
    Ok(Reading {
        command,
        root,
        origin: LogOrigin::Program,
        partial: false,
    })
}

/// Команда Compose для запущенного проекта. Программе, которая знает проект по
/// имени, файлы не нужны: журнал виден и у испорченного.
fn project_command(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    project: &str,
    arguments: &str,
) -> Result<String, AppError> {
    if !is_project_name(project) {
        return Err(refused(LogReason::BadName));
    }
    let program = find_program(client, profile, store, runtime)?
        .ok_or_else(|| refused(LogReason::NoCompose))?;
    let source = if program.works_by_name() {
        ComposeSource::by_name(project)
    } else {
        running_sources(client, profile, store, runtime)?
            .into_iter()
            .find(|source| source.name.as_deref() == Some(project))
            .ok_or_else(|| refused(LogReason::NotFound))?
    };
    Ok(compose_command(program, &source, arguments))
}

/// Чтение файла внутри работающего контейнера. Оно идёт от root контейнера: кто
/// управляет Docker, и так может там всё, а журнал бывает закрыт от пользователя
/// образа.
fn container_file(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    (name, path): (&str, &str),
    lines: u32,
) -> Result<Reading, AppError> {
    let runtime = runtime_of(client)?;
    if !container_state(client, profile, store, &runtime, name)? {
        return Err(refused(LogReason::NotRunning));
    }
    let shell = container_runtime::find_shell(client, profile, store, &runtime, name)?
        .ok_or_else(|| refused(LogReason::NoShell))?;
    let inside = |interactive: &str, script: &str, arguments: &[&str]| {
        format!(
            "{} exec{interactive} --user 0 {} {} {}",
            runtime.program,
            quote_shell(name),
            quote_shell(shell),
            script_call(script, arguments)
        )
    };
    let answer = container_runtime::run(
        client,
        profile,
        store,
        &runtime,
        &inside("", SOURCE_SCRIPT, &["file", path]),
        Some(SOURCE_LIMIT_BYTES),
        COMMAND_TIMEOUT,
    )?;
    match Found::parse(&answer.stdout) {
        Some(Found::Readable(_)) => {}
        Some(Found::Missing) => return Err(refused(LogReason::NotFound)),
        Some(Found::Denied) => return Err(refused(LogReason::NeedsRoot)),
        Some(_) => return Err(refused(LogReason::NotAFile)),
        None => return Err(LogFailure::new(LogReason::NotStarted, &command_error(&answer)).into()),
    }
    // Связь с приложением `log_follow.sh` держит в дескрипторе 3.
    let command = format!(
        "exec {} <&3",
        inside(" -i", CONTAINER_FILE_SCRIPT, &[&lines.to_string(), path])
    );
    let origin = LogOrigin::File {
        path: path.to_string(),
    };
    through_runtime(client, profile, store, &runtime, command)
        .map(|reading| Reading { origin, ..reading })
}

/// Файлы журналов из `/var/log`, свежие первыми. Читается от root, если он
/// доступен: иначе закрытые папки не видны. Отказ — папки нет.
pub fn log_files(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<LogFiles, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        let list = client.exec_posix_script_bounded(FILES_SCRIPT, &[FILE_COUNT], FILES_LIMIT_BYTES);
        let files = parse_files(&list?);
        let closed = files.closed_folders || files.files.iter().any(|file| !file.readable);
        if !closed || sudo::root_gap(client, profile, store)?.is_some() {
            return Ok(files);
        }
        sudo::execute_privileged_posix_script_bounded(
            client,
            profile,
            store,
            FILES_SCRIPT,
            &[FILE_COUNT],
            FILES_LIMIT_BYTES,
        )
        .map(|list| parse_files(&list))
    })
}

/// Разбирает ответ `log_files.sh`; испорченная строка пропускается.
fn parse_files(output: &str) -> LogFiles {
    let file = |line: &str| {
        let fields: Vec<&str> = line.strip_prefix("file\t")?.splitn(4, '\t').collect();
        let [size, modified, readable, path] = fields[..] else {
            return None;
        };
        Some(LogFile {
            path: path.to_string(),
            size: size.parse().ok()?,
            modified: modified.parse().ok()?,
            readable: readable == "yes",
        })
    };
    LogFiles {
        files: output.lines().filter_map(file).collect(),
        closed_folders: output.lines().any(|line| line == "closed"),
        truncated: output.lines().any(|line| line == "more"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Запрос этого источника.
    fn request(source: LogSource) -> LogRequest {
        LogRequest {
            source,
            lines: 100,
            since: None,
            level: None,
        }
    }

    /// Причина отказа из ошибки.
    fn reason(error: &AppError) -> LogReason {
        LogFailure::of(error).unwrap().reason
    }

    /// Ответ пробы разбирается целиком, вместе с пробелами пути.
    #[test]
    fn the_answer_of_the_probe_is_read() {
        for (answer, found) in [
            ("journal full\n", Some(Found::Journal { full: true })),
            ("journal own\n", Some(Found::Journal { full: false })),
            ("buffer whole\n", Some(Found::Buffer { whole: true })),
            ("buffer lines\n", Some(Found::Buffer { whole: false })),
            (
                "readable /var/log/my app .log\n",
                Some(Found::Readable("/var/log/my app .log".to_string())),
            ),
            ("denied /x\n", Some(Found::Denied)),
            ("other /x\n", Some(Found::Other)),
            ("missing /x\n", Some(Found::Missing)),
            ("none\n", Some(Found::Nothing)),
            ("", None),
            ("sh: not found", None),
        ] {
            assert_eq!(Found::parse(answer), found, "{answer:?}");
        }
    }

    /// Журнал systemd отбирается службой, временем и уровнем, а неполный назван
    /// неполным.
    #[test]
    fn the_journal_is_asked_with_its_filters() {
        let mut wanted = request(LogSource::System);
        let whole = local(
            (Found::Journal { full: true }, None, None),
            &wanted,
            None,
            100,
        )
        .unwrap();
        assert_eq!(
            whole.command,
            "exec journalctl -q -f -n 100 --no-pager -o short-iso"
        );
        assert!(!whole.partial);
        wanted.since = Some(LogPeriod::Hour);
        wanted.level = Some(LogLevel::Error);
        let own = local(
            (Found::Journal { full: false }, None, None),
            &wanted,
            Some("a b.service"),
            5,
        )
        .unwrap();
        assert!(own.command.ends_with(
            " -n 5 --no-pager -o short-iso -u 'a b.service' --since '1 hour ago' -p err"
        ));
        assert!(own.partial);
    }

    /// Каждый ответ без журнала — своя причина, а закрытый файл называет, почему
    /// нет root.
    #[test]
    fn what_cannot_be_read_is_named() {
        let wanted = request(LogSource::System);
        let refusal = |found, gap| {
            reason(
                &local((found, None, gap), &wanted, None, 5)
                    .err()
                    .expect("no log"),
            )
        };
        let gap = LogFailure::new(LogReason::PasswordMissing, "");
        assert_eq!(
            refusal(Found::Denied, Some(gap)),
            LogReason::PasswordMissing
        );
        assert_eq!(refusal(Found::Denied, None), LogReason::NeedsRoot);
        assert_eq!(refusal(Found::Other, None), LogReason::NotAFile);
        assert_eq!(refusal(Found::Missing, None), LogReason::NotFound);
        assert_eq!(refusal(Found::Nothing, None), LogReason::NoSystemLog);
    }

    /// Путь файла абсолютный и в одну строку; имя не похоже на ключ программы.
    #[test]
    fn paths_and_names_are_checked() {
        assert!(check_path("/var/log/my app.log").is_ok());
        for path in ["", "var/log/a", "/a\nb", "/a\0b"] {
            assert_eq!(reason(&check_path(path).unwrap_err()), LogReason::BadPath);
        }
        for name in ["web_1.a-b", "0ab", "_x"] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        for name in ["", "-f", "a b", "a;b", "a/b"] {
            assert_eq!(
                reason(&check_name(name).unwrap_err()),
                LogReason::BadName,
                "{name}"
            );
        }
    }

    /// Список файлов: табуляция в имени остаётся в имени, неизвестное пропущено.
    #[test]
    fn the_list_of_files_is_read() {
        let list =
            parse_files("closed\nfile\t5\t17\tyes\t/var/log/a\tb.log\nfile\tx\t1\tno\t/c\nmore\n");
        assert_eq!(
            list.files,
            [LogFile {
                path: "/var/log/a\tb.log".to_string(),
                size: 5,
                modified: 17,
                readable: true,
            }]
        );
        assert!(list.closed_folders && list.truncated);
    }
}
