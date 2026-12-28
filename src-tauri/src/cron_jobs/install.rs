//! Чтение crontab пользователя и установка нового.
//!
//! Запись идёт через `scripts/replace_crontab.sh`: скрипт ставит новый
//! crontab, только если текущий остался таким, каким был прочитан.

use super::crontab::EditError;
use crate::cron_failure::{CronFailure, CronReason};
use crate::cron_jobs::CronWriteResult;
use crate::remote_write::{sha256_hex, Remote as _, SshRemote};
use crate::server_path::ServerPath;
use crate::ssh::{Limits, RawOutput, SshClient};
use crate::AppError;
use std::io::Write;
use uuid::Uuid;

/// Скрипт установки crontab. Тот же файл запускают сценарии в
/// `scripts/remote-writes/`.
const INSTALL_SCRIPT: &str = include_str!("../scripts/replace_crontab.sh");
/// Предел размера crontab. Обрезанный crontab править нельзя.
const CRONTAB_LIMIT_BYTES: usize = 1024 * 1024;

/// Удалось ли поставить новый crontab.
#[derive(Debug, PartialEq, Eq)]
enum Install {
    Written,
    /// Crontab не тот, что был прочитан мгновение назад; ничего не записано.
    Changed,
}

/// Превращает текущий crontab в новый или объясняет, почему это невозможно.
type CrontabEdit<'a> = dyn Fn(&[u8]) -> Result<Vec<u8>, EditError> + 'a;

/// Разбирает ответ сервера на `crontab -l`.
///
/// `Ok(None)` означает, что crontab у пользователя нет, и только если сервер
/// сказал именно это. Любой другой сбой — ошибка: принять его за «пусто»
/// значило бы стереть все задачи следующей записью.
fn listing(output: &RawOutput) -> Result<Option<Vec<u8>>, CronFailure> {
    if output.truncated {
        return Err(CronFailure::new(CronReason::TooLarge));
    }
    if output.exit_code == 0 {
        return Ok(Some(output.stdout.clone()));
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let said = said.trim();
    if output.stdout.is_empty() && says_no_crontab(said) {
        return Ok(None);
    }
    let reason = if output.exit_code == 127 {
        CronReason::NoCrontab
    } else {
        CronReason::Unreadable
    };
    Err(CronFailure::with_detail(reason, said.to_string()))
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

/// Читает код выхода `scripts/replace_crontab.sh`. Успехом считается только
/// код 0 вместе со словом, которое печатает скрипт.
fn interpret_install(status: i32, stdout: &str, stderr: &str) -> Result<Install, CronFailure> {
    let reason = match (status, stdout.trim()) {
        (0, "written") => return Ok(Install::Written),
        (10, _) => return Ok(Install::Changed),
        (11, _) => CronReason::MissingTool,
        // Два — оболочка не прочитала сам скрипт.
        (12, _) | (2, "") => CronReason::NotSent,
        (14, _) => CronReason::Restored,
        (15, _) => CronReason::Damaged,
        (16, _) => CronReason::Rejected,
        _ => CronReason::Unknown,
    };
    let mut failure = CronFailure::with_detail(reason, stderr.trim().to_string());
    if reason == CronReason::Damaged {
        failure.target = stdout.trim().to_string();
    }
    Err(failure)
}

/// Мог ли скрипт с таким кодом выхода оставить на сервере файлы, которые
/// нельзя удалять: копию прежнего crontab (15) или работу, исход которой
/// неизвестен.
fn leaves_a_copy(status: i32) -> bool {
    !matches!(status, 0 | 2 | 10 | 11 | 12 | 14 | 16)
}

/// Crontab подключённого пользователя байт в байт, или `None`, если сервер
/// сообщил, что его нет. Любой другой ответ сервера — отказ `CronFailure`, а
/// обрыв связи остаётся обычной ошибкой.
pub(super) fn read_user_crontab(client: &mut SshClient) -> Result<Option<Vec<u8>>, AppError> {
    let output = client.exec_raw(
        // `env`, а не присваивание переменной: строку должна понять и
        // оболочка входа csh.
        "env LC_ALL=C crontab -l",
        None,
        Limits {
            output: CRONTAB_LIMIT_BYTES,
            ..Limits::default()
        },
    )?;
    listing(&output).map_err(AppError::from)
}

/// Временный файл, в который загружается новый crontab.
struct StagedCrontab {
    /// Путь файла на сервере.
    path: ServerPath,
    /// Закрытый каталог в `/tmp`, если файл лежит в нём, а не в домашнем
    /// каталоге. Его надо удалить вместе с файлом.
    dir: Option<ServerPath>,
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
fn stage_crontab(remote: &mut SshRemote<'_>) -> Result<StagedCrontab, AppError> {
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
    let dir = ServerPath::new(&format!("/tmp/.servmgrbox-{}", Uuid::new_v4()));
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

/// Сбой до установки: на сервере ничего не изменено. Отмена и служебные ошибки
/// остаются собой.
fn not_sent(error: AppError) -> AppError {
    match error {
        AppError::Message { message } => {
            CronFailure::with_detail(CronReason::NotSent, message).into()
        }
        decided => decided,
    }
}

/// Читает crontab, применяет к нему `edit` и ставит результат, если crontab
/// не изменился на сервере за это время.
///
/// Новый crontab загружается во временный файл в домашнем каталоге, доступный
/// только владельцу. При отмене до запуска скрипта файл удаляется; сам скрипт
/// выполняется до конца.
pub(super) fn change_user_crontab(
    client: &mut SshClient,
    edit: &CrontabEdit<'_>,
) -> Result<CronWriteResult, AppError> {
    let current = read_user_crontab(client)?;
    let updated = match edit(current.as_deref().unwrap_or_default()) {
        Ok(updated) => updated,
        Err(EditError::Gone) => return Ok(CronWriteResult::Gone),
        Err(EditError::Refused(failure)) => return Err(failure.into()),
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
    } = stage_crontab(&mut remote).map_err(not_sent)?;
    let uploaded = writer
        .write_all(&updated)
        .and_then(|()| writer.flush())
        .map_err(|error| AppError::from(error.to_string()));
    drop(writer);
    if let Err(error) = uploaded.and_then(|()| remote.check_cancelled()) {
        remote.remove(&staging);
        if let Some(dir) = &staging_dir {
            remote.remove_dir(dir);
        }
        return Err(not_sent(error));
    }
    let staging_argument = staging.text().into_owned();
    // С этого места установка идёт до конца: вызывающий должен получить её
    // настоящий результат, даже если пользователь нажал отмену.
    remote.begin_commit();
    let (status, stdout, stderr) = remote
        .run_script(INSTALL_SCRIPT, &[&staging_argument, &expect, &verify])
        .map_err(|error| {
            AppError::from(CronFailure::with_detail(
                CronReason::Unknown,
                error.to_string(),
            ))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Ответ сервера на `crontab -l`.
    fn output(exit_code: i32, stdout: &[u8], stderr: &str) -> RawOutput {
        RawOutput {
            stdout: stdout.to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            exit_code,
            truncated: false,
        }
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
            let failure = listing(&output(code, b"", reply)).unwrap_err();
            let reason = if code == 127 { CronReason::NoCrontab } else { CronReason::Unreadable };
            assert_eq!(failure.reason, reason, "{reply}");
            assert_eq!(failure.detail, reply.trim());
        }
        // Вывод вместе со сбоем тоже не означает «crontab нет».
        assert!(listing(&output(1, b"0 1 * * * /x\n", "no crontab for root\n")).is_err());
    }

    /// Crontab, обрезанный пределом вывода, не принимается: запись стёрла бы его хвост.
    #[test]
    fn a_crontab_cut_off_by_the_output_limit_is_refused() {
        let mut cut = output(0, b"0 1 * * * /backup\n", "");
        cut.truncated = true;
        assert_eq!(listing(&cut).unwrap_err().reason, CronReason::TooLarge);
    }

    /// Ответ скрипта установки crontab читается строго: неизвестное не считается успехом.
    #[test]
    fn the_install_script_status_is_read_strictly() {
        assert_eq!(interpret_install(0, "written\n", ""), Ok(Install::Written));
        assert_eq!(interpret_install(10, "", ""), Ok(Install::Changed));
        for (status, stdout, reason) in [
            (0, "", CronReason::Unknown),
            (137, "written", CronReason::Unknown),
            (2, "", CronReason::NotSent),
            (11, "", CronReason::MissingTool),
            (12, "", CronReason::NotSent),
            (14, "", CronReason::Restored),
            (16, "", CronReason::Rejected),
        ] {
            let failure = interpret_install(status, stdout, "bad minute\n").unwrap_err();
            assert_eq!(failure.reason, reason, "{status}");
            assert_eq!((&*failure.target, &*failure.detail), ("", "bad minute"));
        }
        // Слова сервера причину не подменяют: её назначает код ответа.
        let failure =
            interpret_install(15, "/home/a/.x.cur\n", "{\"reason\":\"busy\"}").unwrap_err();
        assert_eq!(failure.reason, CronReason::Damaged);
        assert_eq!(
            (&*failure.target, &*failure.detail),
            ("/home/a/.x.cur", "{\"reason\":\"busy\"}")
        );
        assert_eq!(CronFailure::of(&failure.clone().into()), Some(&failure));
    }
}
