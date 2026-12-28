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
use crate::ssh::{command_error, posix_script_command, with_client, ExecOutput, SshClient};
use crate::storage::Store;
use crate::sudo::{root_or_gap, RootGap};
use crate::AppError;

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
) -> Result<ProcessList, AppError> {
    with_client(store, server_id, operation_id, |client, _| {
        let mark = new_mark();
        let output = client.exec_posix_script_bounded(
            &marked(LIST_SCRIPT, &mark),
            &[if twice { "yes" } else { "no" }],
            LIST_LIMIT,
        )?;
        parse::list(&output, &mark).ok_or_else(|| "The server did not report its processes".into())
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
) -> Result<ProcessDetails, AppError> {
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
            GONE => Err(ProcessFailure::new(ProcessReason::Gone, "").into()),
            _ => Err(command_error(&output).into()),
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
) -> Result<SignalOutcome, AppError> {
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
) -> Result<SignalOutcome, AppError> {
    let (pid, started) = (target.pid.to_string(), target.started_ticks.to_string());
    let arguments = [
        pid.as_str(),
        started.as_str(),
        if force { "KILL" } else { "TERM" },
        if access_loss_accepted { "yes" } else { "no" },
    ];
    let command = posix_script_command("env LC_ALL=C sh -s", &arguments);
    let mut output = client.exec_with_input(&command, Some(SIGNAL_SCRIPT.as_bytes()))?;
    if output.exit_code == NEEDS_ROOT {
        // Отказ — только то, что случилось до запуска скрипта. Ошибка самого
        // запуска остаётся как есть: сигнал мог дойти и оборвать связь.
        let access = root_or_gap(client, profile, store)?.map_err(root_refusal)?;
        let (command, input) = access.wrap(&command, Some(SIGNAL_SCRIPT.as_bytes()));
        output = client.exec_with_input(&command, input.as_ref().map(|input| input.as_slice()))?;
    }
    outcome(&output).map_err(AppError::from)
}

/// Отказ sudo с причиной.
fn root_refusal(gap: RootGap) -> ProcessFailure {
    match gap {
        RootGap::PasswordMissing => ProcessFailure::new(ProcessReason::PasswordMissing, ""),
        RootGap::PasswordRejected => ProcessFailure::new(ProcessReason::PasswordRejected, ""),
        RootGap::NeedsRoot(words) => ProcessFailure::new(ProcessReason::NeedsRoot, &words),
    }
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
mod tests {
    use super::*;

    /// Ответ скрипта с этим кодом.
    fn answer(exit_code: i32) -> ExecOutput {
        ExecOutput {
            stdout: String::new(),
            stderr: "kill: no".to_string(),
            exit_code,
        }
    }

    /// Каждый код скрипта назван своим исходом или отказом, а незнакомый — не
    /// успехом.
    #[test]
    fn every_code_of_the_script_has_its_meaning() {
        for (code, wanted) in [
            (0, SignalOutcome::Ended),
            (46, SignalOutcome::Running),
            (47, SignalOutcome::Zombie),
        ] {
            assert_eq!(outcome(&answer(code)), Ok(wanted));
        }
        for (code, wanted) in [
            (43, ProcessReason::Gone),
            (48, ProcessReason::Init),
            (49, ProcessReason::Kernel),
            (50, ProcessReason::CutsAccess),
            (51, ProcessReason::Zombie),
        ] {
            assert_eq!(outcome(&answer(code)), Err(ProcessFailure::new(wanted, "")));
        }
        for code in [1, 44, 127] {
            assert_eq!(
                outcome(&answer(code)),
                Err(ProcessFailure::new(ProcessReason::Failed, "kill: no"))
            );
        }
    }

    /// Отказ sudo получает причину.
    #[test]
    fn a_refusal_of_sudo_has_its_reason() {
        assert_eq!(
            root_refusal(RootGap::PasswordMissing),
            ProcessFailure::new(ProcessReason::PasswordMissing, "")
        );
        assert_eq!(
            root_refusal(RootGap::PasswordRejected),
            ProcessFailure::new(ProcessReason::PasswordRejected, "")
        );
        assert_eq!(
            root_refusal(RootGap::NeedsRoot("not in sudoers".to_string())),
            ProcessFailure::new(ProcessReason::NeedsRoot, "not in sudoers")
        );
    }
}

#[cfg(test)]
mod live_tests;
