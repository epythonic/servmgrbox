//! Раздел «Место на диске»: какие диски есть, что на них занимает место и
//! сколько его у контейнеров.
//!
//! Список дисков дешёвый и читается по соединению экранов. Обход папок нагружает
//! диск, поэтому его начинает пользователь, и идёт он по второму соединению.
//! Ничего на сервере раздел не меняет.

mod containers;
mod parse;

use crate::file_systems;
use crate::models::{
    DiskMeasurement, FileSystem, MeasureGap, MeasureOutcome, RightsGap, ServerProfile,
};
use crate::script_output::{new_mark, over_stdin};
use crate::ssh::{
    is_control_error, with_client, with_long_work_client, LiveStep, SshClient, OPERATION_CANCELLED,
};
use crate::storage::Store;
use crate::sudo::{root_access, PASSWORD_MISSING, PASSWORD_REJECTED};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub(crate) use containers::usage as container_usage;

/// Скрипт обхода вместе с опросом удалённых файлов; их же проверяют сценарии в
/// `scripts/access/`.
const MEASURE_SCRIPT: &str = concat!(
    include_str!("scripts/disk_measure.sh"),
    include_str!("scripts/disk_held_files.sh")
);
/// Предел списка дисков.
const LIST_LIMIT: usize = 1024 * 1024;
/// Сколько секунд ждать одну сетевую файловую систему.
const PATIENCE: u8 = 3;
/// Предел ответа обхода: пять тысяч записей с длинными путями.
const MEASURE_LIMIT: usize = 64 * 1024 * 1024;
/// Срок обхода на сервере.
const WALK_LIMIT: Duration = Duration::from_secs(600);
/// Сколько сверх срока ждать конец ответа: за обходом идёт опрос процессов.
const ANSWER_MARGIN: Duration = Duration::from_secs(90);
/// Сколько ждать, что обход прекратится, после просьбы об этом.
const STOP_PATIENCE: Duration = Duration::from_secs(10);
/// Самая мелкая запись, которую показывать, килобайт.
const SMALLEST: u64 = 1024;
/// Во сколько раз запись может быть меньше ожидаемого размера папки. Занято на
/// диске бывает намного больше, чем лежит в папке, поэтому запас большой, а длину
/// списка ограничивает сам скрипт.
const FINEST_SHARE: u64 = 100_000;

/// Файловые системы сервера. Root не нужен.
pub(crate) fn list(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<FileSystem>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let output = client.exec_posix_script_bounded(
            &file_systems::script(PATIENCE, false),
            &[],
            LIST_LIMIT,
        )?;
        let found = file_systems::parse(&output.lines().collect::<Vec<_>>());
        if found.is_empty() {
            return Err("The server did not report its file systems".to_string());
        }
        Ok(found)
    })
}

/// Обходит папку и называет самое большое в ней. `expected_bytes` — сколько в ней
/// примерно занято: от этого зависит, что считать мелким. Отмена операции
/// останавливает обход на сервере.
pub(crate) fn measure(
    store: &Store,
    server_id: &str,
    folder: &str,
    expected_bytes: u64,
    operation_id: Option<&str>,
) -> Result<MeasureOutcome, String> {
    if !folder.starts_with('/') || folder.contains(['\n', '\r', '\0']) {
        return Err("The folder must be an absolute path on one line".to_string());
    }
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let (mark, spelled) = (new_mark(), spelled(folder));
        let floor = (expected_bytes / 1024 / FINEST_SHARE).max(SMALLEST);
        let work = format!("{folder}\n{spelled}\n{floor}\n{}", WALK_LIMIT.as_secs());
        let (command, input) = over_stdin(MEASURE_SCRIPT, &work, &mark);
        let Launch {
            gap,
            command,
            input,
        } = with_best_rights(client, profile, store, command, input)?;
        let output = follow(client, &command, &input, &mark)?;
        Ok(match parse::measurement(&output, &mark, folder, &spelled) {
            Some(measured) => MeasureOutcome::Measured {
                measurement: Box::new(DiskMeasurement { gap, ..measured }),
            },
            None => MeasureOutcome::NoFolder,
        })
    })
}

/// Папка в необычном написании: к пути дописаны `/.` и `//.` в случайном порядке.
/// du повторяет его в каждой строке, а имя файла угадать его не может.
fn spelled(folder: &str) -> String {
    let chance = uuid::Uuid::new_v4().as_u128();
    let mut text = folder.trim_end_matches('/').to_string();
    for bit in 0..40 {
        text.push_str(if chance >> bit & 1 == 1 { "//." } else { "/." });
    }
    text
}

/// Готовая к запуску команда обхода.
struct Launch {
    /// Почему она идёт без root.
    gap: Option<MeasureGap>,
    command: String,
    /// Ввод; с sudo в нём стоит пароль.
    input: Zeroizing<Vec<u8>>,
}

/// Та же команда от root, если он доступен без вопросов; иначе от пользователя
/// соединения. Пароль проверяется один раз, до обхода.
fn with_best_rights(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    command: String,
    input: Vec<u8>,
) -> Result<Launch, String> {
    let (reason, detail) = match root_access(client, profile, store) {
        Ok(access) => {
            let (command, input) = access.wrap(&command, Some(&input));
            return Ok(Launch {
                gap: None,
                command,
                input: input.unwrap_or_default(),
            });
        }
        Err(error) if is_control_error(&error) => return Err(error),
        Err(error) if error == PASSWORD_MISSING => (RightsGap::PasswordMissing, String::new()),
        Err(error) if error == PASSWORD_REJECTED => (RightsGap::PasswordRejected, String::new()),
        Err(error) => (RightsGap::NeedsRoot, error),
    };
    Ok(Launch {
        gap: Some(MeasureGap { reason, detail }),
        command,
        input: Zeroizing::new(input),
    })
}

/// Ведёт обход до конца ответа. При отмене просит скрипт остановиться и ждёт его
/// последнего слова: только тогда ясно, что диск больше не читают.
fn follow(
    client: &mut SshClient,
    command: &str,
    input: &[u8],
    mark: &str,
) -> Result<String, String> {
    let cancelled = client.cancellation_token();
    let is_cancelled = || {
        cancelled
            .as_ref()
            .is_some_and(|token| token.load(std::sync::atomic::Ordering::SeqCst))
    };
    client.check_cancelled()?;
    let channel = client.open_channel()?;
    let end = format!("\n{mark} end\n");
    let (mut output, mut complaint) = (Vec::new(), Vec::new());
    let started = Instant::now();
    let mut stopping: Option<Instant> = None;
    let mut late = false;
    client.exec_live(channel, command, input, |printed, said| {
        output.extend_from_slice(printed);
        if complaint.len() < 4096 {
            complaint.extend_from_slice(said);
        }
        if output.ends_with(end.as_bytes()) || output.len() > MEASURE_LIMIT {
            return LiveStep::Finish;
        }
        if started.elapsed() > WALK_LIMIT + ANSWER_MARGIN
            || stopping.is_some_and(|since| since.elapsed() > STOP_PATIENCE)
        {
            late = true;
            return LiveStep::Finish;
        }
        if stopping.is_none() && is_cancelled() {
            stopping = Some(Instant::now());
            return LiveStep::Send(b"stop\n");
        }
        LiveStep::Wait
    })?;
    if is_cancelled() {
        return Err(OPERATION_CANCELLED.to_string());
    }
    if output.ends_with(end.as_bytes()) {
        return Ok(String::from_utf8_lossy(&output).into_owned());
    }
    let complaint = String::from_utf8_lossy(&complaint);
    Err(if output.len() > MEASURE_LIMIT {
        "The answer of the server is too large".to_string()
    } else if late {
        "The server did not finish measuring in time".to_string()
    } else if complaint.trim().is_empty() {
        "The server ended the measuring without an answer".to_string()
    } else {
        complaint.trim().to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Написание папки каждый раз новое, ведёт в неё же и для корня не теряет
    /// первой черты.
    #[test]
    fn a_folder_is_spelled_anew_every_time() {
        let (one, other) = (spelled("/srv/data/"), spelled("/srv/data"));
        assert_ne!(one, other);
        assert!(one.starts_with("/srv/data/") && one.ends_with("/."));
        assert_eq!(one["/srv/data".len()..].replace(['/', '.'], ""), "");
        assert_eq!(one.matches('.').count(), 40);
        assert!(spelled("/").starts_with('/'));
    }
}

#[cfg(test)]
mod live_tests;
