//! Чтение crontab пользователя и установка нового.
//!
//! Запись идёт через `scripts/replace_crontab.sh`: скрипт ставит новый
//! crontab, только если текущий остался таким, каким был прочитан.

use super::crontab::EditError;
use crate::models::CronWriteResult;
use crate::remote_write::{sha256_hex, Remote as _, SshRemote};
use crate::ssh::{sanitize_remote_message, RawOutput, SshClient, COMMAND_TIMEOUT};
use std::io::Write;
use std::path::PathBuf;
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

/// Crontab подключённого пользователя байт в байт, или `None`, если сервер
/// сообщил, что его нет. Любой другой сбой чтения — ошибка.
pub(super) fn read_user_crontab(client: &mut SshClient) -> Result<Option<Vec<u8>>, String> {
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
pub(super) fn change_user_crontab(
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
}
