//! Раздел «Процессы»: список с нагрузкой, сведения об одном процессе и его
//! завершение.
//!
//! Всё берётся из `/proc`: программы `ps` на сервере может не быть, а её процент
//! процессора — среднее за всю жизнь процесса. Процесс узнаётся по номеру и
//! времени запуска, поэтому сигнал не достанется тому, кто занял его номер.

mod parse;

use crate::models::{ProcessDetails, ProcessList, ServerProfile, SignalOutcome};
use crate::process_failure::{ProcessFailure, ProcessReason};
use crate::script_output::new_mark;
use crate::ssh::{
    command_error, is_control_error, posix_script_command, with_client, ExecOutput, SshClient,
    COMMAND_TIMEOUT,
};
use crate::storage::Store;
use crate::sudo::{run_root_script, PASSWORD_MISSING, PASSWORD_REJECTED};

/// Скрипты раздела; те же файлы проверяют сценарии в `scripts/access/`.
const LIST_SCRIPT: &str = include_str!("scripts/process_list.sh");
const DETAILS_SCRIPT: &str = include_str!("scripts/process_details.sh");
const SIGNAL_SCRIPT: &str = include_str!("scripts/signal_process.sh");
/// Предел вывода списка: на процесс приходится меньше килобайта.
const LIST_LIMIT: usize = 32 * 1024 * 1024;
/// Предел сведений: командная строка до 64 КБ и несколько путей.
const DETAILS_LIMIT: usize = 256 * 1024;
/// Код скриптов: процесса уже нет или его номер занял другой.
const GONE: i32 = 43;
/// Код `SIGNAL_SCRIPT`: процесс чужой, сигнал не отправлен.
const NEEDS_ROOT: i32 = 44;

/// Процесс, который видит пользователь.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub pid: u32,
    /// Время запуска в тиках: номер мог перейти к другому процессу.
    pub started_ticks: u64,
}

/// Скрипт с меткой в первой строке. В аргументах её увидел бы любой процесс
/// сервера, а скрипты печатают чужие командные строки.
fn marked(script: &str, mark: &str) -> String {
    format!("mark={mark}\n{script}")
}

/// Все процессы, которые сервер показывает пользователю соединения. С `twice`
/// счётчики читаются дважды с паузой в полсекунды.
pub(crate) fn list(
    store: &Store,
    server_id: &str,
    twice: bool,
    operation_id: Option<&str>,
) -> Result<ProcessList, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let mark = new_mark();
        let output = client.exec_posix_script_bounded(
            &marked(LIST_SCRIPT, &mark),
            &[if twice { "yes" } else { "no" }],
            LIST_LIMIT,
        )?;
        parse::list(&output, &mark)
            .ok_or_else(|| "The server did not report its processes".to_string())
    })
}

/// Сведения о процессе, которых нет в списке. Root не нужен: чего пользователю
/// не видно, то приходит пустым.
pub(crate) fn read(
    store: &Store,
    server_id: &str,
    pid: u32,
    started_ticks: u64,
    operation_id: Option<&str>,
) -> Result<ProcessDetails, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let mark = new_mark();
        let output = client.exec_with_input(
            &posix_script_command(
                "env LC_ALL=C sh -s",
                &[&pid.to_string(), &started_ticks.to_string()],
            ),
            Some(marked(DETAILS_SCRIPT, &mark).as_bytes()),
        )?;
        match output.exit_code {
            0 if output.stdout.len() <= DETAILS_LIMIT => Ok(parse::details(&output.stdout, &mark)),
            GONE => Err(ProcessFailure::new(ProcessReason::Gone, "").into_error()),
            _ => Err(command_error(&output)),
        }
    })
}

/// Завершает процесс и ждёт исхода до трёх секунд. Сигнал уходит не больше
/// одного раза: от пользователя соединения или, если процесс чужой, от root.
///
/// Ошибка с `ProcessFailure` значит, что сигнала не было. Обрыв связи исхода не
/// называет: сигнал мог дойти.
pub(crate) fn signal(
    store: &Store,
    server_id: &str,
    target: Target,
    force: bool,
    access_loss_accepted: bool,
    operation_id: Option<&str>,
) -> Result<SignalOutcome, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        send(client, profile, store, target, force, access_loss_accepted)
    })
}

/// Отправляет сигнал на уже взятом соединении.
fn send(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    target: Target,
    force: bool,
    access_loss_accepted: bool,
) -> Result<SignalOutcome, String> {
    let (pid, started) = (target.pid.to_string(), target.started_ticks.to_string());
    let arguments = [
        pid.as_str(),
        started.as_str(),
        if force { "KILL" } else { "TERM" },
        if access_loss_accepted { "yes" } else { "no" },
    ];
    let mut output = client.exec_with_input(
        &posix_script_command("env LC_ALL=C sh -s", &arguments),
        Some(SIGNAL_SCRIPT.as_bytes()),
    )?;
    if output.exit_code == NEEDS_ROOT {
        client.check_cancelled()?;
        output = run_root_script(
            client,
            profile,
            store,
            SIGNAL_SCRIPT,
            &arguments,
            COMMAND_TIMEOUT,
        )
        .map_err(root_refusal)?;
    }
    outcome(&output).map_err(ProcessFailure::into_error)
}

/// Отказ sudo с причиной. Обрыв связи и служебные вопросы остаются как есть.
fn root_refusal(error: String) -> String {
    if is_control_error(&error) {
        return error;
    }
    // Эти слова пишет само приложение: интерфейс скажет их на своём языке.
    let failure = if error == PASSWORD_MISSING {
        ProcessFailure::new(ProcessReason::PasswordMissing, "")
    } else if error == PASSWORD_REJECTED {
        ProcessFailure::new(ProcessReason::PasswordRejected, "")
    } else {
        ProcessFailure::new(ProcessReason::NeedsRoot, &error)
    };
    failure.into_error()
}

/// Исход по коду `SIGNAL_SCRIPT`.
fn outcome(output: &ExecOutput) -> Result<SignalOutcome, ProcessFailure> {
    let refuse = |reason| Err(ProcessFailure::new(reason, ""));
    match output.exit_code {
        0 => Ok(SignalOutcome::Ended),
        46 => Ok(SignalOutcome::Running),
        47 => Ok(SignalOutcome::Zombie),
        GONE => refuse(ProcessReason::Gone),
        48 => refuse(ProcessReason::Init),
        49 => refuse(ProcessReason::Kernel),
        50 => refuse(ProcessReason::CutsAccess),
        51 => refuse(ProcessReason::Zombie),
        _ => Err(ProcessFailure::new(
            ProcessReason::Failed,
            &command_error(output),
        )),
    }
}

#[cfg(test)]
mod live_tests;
