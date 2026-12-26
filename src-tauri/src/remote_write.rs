//! Замена файла на сервере без риска его потерять.
//!
//! Новое содержимое сначала загружается в закрытый каталог, доступный только
//! владельцу. Затем один скрипт на сервере (`scripts/replace_file.sh`)
//! проверяет, что целевой файл остался таким, каким его видел вызывающий, и
//! подменяет его. Между проверкой и подменой нет обмена по сети, поэтому
//! обрыв связи не оставляет файл записанным наполовину.
//!
//! Каталог, а не файл рядом с целевым, нужен для защиты от подмены: каталогом
//! цели может управлять другой пользователь сервера, а запись часто идёт от
//! root. В закрытый каталог посторонний попасть не может, и скрипт работает
//! с загрузкой только изнутри него.
//!
//! Это общий слой: разделы приложения (редактор, загрузка, SSH-ключи, cron)
//! пишут на сервер только через него.

use crate::models::{ServerProfile, WriteRefusal};
use crate::ssh::{
    ensure_not_cancelled, error_text, is_control_error, posix_script_command,
    sanitize_remote_message, SshClient, LONG_COMMAND_TIMEOUT,
};
use crate::storage::Store;
use crate::sudo::run_root_script_with_data;
use sha2::{Digest, Sha256};
use ssh2::{ErrorCode, FileStat, OpenFlags, OpenType, Sftp};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};
use std::time::Duration;
use uuid::Uuid;

/// Скрипт замены файла. Тот же файл запускают сценарии в `scripts/remote-writes/`.
const REPLACE_SCRIPT: &str = include_str!("scripts/replace_file.sh");
/// Приём содержимого от root; стоит перед скриптом замены. Его запускают сценарии в
/// `scripts/packages/`.
const STAGE_SCRIPT: &str = include_str!("scripts/stage_upload.sh");
/// Предел вывода скрипта: он печатает одно слово или один путь.
const SCRIPT_OUTPUT_LIMIT: usize = 64 * 1024;
/// Код SFTP «нет такого файла».
pub(crate) const SFTP_NO_SUCH_FILE: i32 = 2;
/// Имя загрузки внутри закрытого каталога. Его же ждёт `replace_file.sh`.
const UPLOAD_NAME: &str = "upload.servmgrbox";
/// Имя копии прежнего содержимого, которую скрипт оставляет после сбоя.
const BACKUP_NAME: &str = "backup.servmgrbox";

/// Что делать, если по пути лежит символическая ссылка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Links {
    /// Писать в файл, на который ссылка указывает; ссылка остаётся ссылкой.
    /// Для редактора: файл открыт по ссылке осознанно.
    Follow,
    /// Отказать. Для загрузки: пользователь подтверждал замену пути, а не
    /// файла, на который ведёт чужая ссылка.
    Refuse,
}

/// Права файла, которого на сервере ещё не было.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NewFileMode {
    /// `0666` за вычетом umask подключённого пользователя, как при обычном
    /// создании файла на сервере.
    Umask,
    /// Только владельцу (`0600`): для секретов и для файлов, прежние права
    /// которых неизвестны.
    Private,
}

/// Каким должен быть целевой файл непосредственно перед заменой.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Expected {
    /// Заменить то, что есть, или создать файл.
    Any,
    /// Файл должен по-прежнему иметь эту сумму SHA-256.
    Sha256(String),
    /// Файла быть не должно; существующий файл никогда не перезаписывается.
    Absent,
}

/// По чему сервер поймёт, что временный файл дошёл целиком.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Verify {
    /// Точная сверка содержимого. Для небольших файлов.
    Sha256(String),
    /// Сверка по размеру: серверу не приходится перечитывать большой файл.
    Size(u64),
}

/// Чем закончилась попытка записи.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReplaceOutcome {
    /// Новое содержимое на месте. `in_place` означает, что файл переписан,
    /// а не подменён, чтобы сохранить владельца, ссылки или ACL.
    Written { in_place: bool },
    /// Файл не тот, что указан в `Expected::Sha256`. `current` — его сумма
    /// сейчас, `None` — файла больше нет. Ничего не изменено.
    Changed { current: Option<String> },
    /// Указано `Expected::Absent`, но файл существует. Ничего не изменено.
    Exists,
    /// Запись отклонена или не удалась до того, как файл был затронут.
    /// `reason` назначен по коду выхода скрипта, `message` — его объяснение.
    Refused {
        reason: WriteRefusal,
        message: String,
    },
    /// Запись оборвалась посередине, прежнее содержимое возвращено. Копия
    /// оставлена на сервере по пути `backup`.
    Restored { backup: String },
    /// Запись оборвалась посередине, прежнее содержимое вернуть не удалось.
    /// Оно осталось только в копии по пути `backup`.
    Damaged { backup: String },
    /// Связь пропала во время замены, результат неизвестен.
    Unknown { message: String },
}

/// Операции на сервере, нужные для замены файла. Приложение реализует их
/// через SSH и SFTP, тесты — в памяти.
pub(crate) trait Remote {
    /// Ошибка, если пользователь отменил операцию.
    fn check_cancelled(&self) -> Result<(), String>;
    /// Существует ли путь; символическая ссылка считается существующей.
    fn exists(&mut self, path: &Path) -> Result<bool, String>;
    /// Настоящий путь файла после раскрытия символических ссылок.
    fn realpath(&mut self, path: &Path) -> Result<PathBuf, String>;
    /// Домашний каталог подключённого пользователя.
    fn home(&mut self) -> Result<PathBuf, String>;
    /// Создаёт каталог, доступный только владельцу. Ошибка, если путь уже
    /// занят.
    fn create_private_dir(&mut self, path: &Path) -> Result<(), String>;
    /// Получился ли каталог закрытым. На файловых системах, где права задаёт
    /// монтирование (vfat, CIFS), каталог нельзя закрыть от других.
    fn is_private_dir(&mut self, path: &Path) -> bool;
    /// Удаляет пустой каталог, если он есть.
    fn remove_dir(&mut self, path: &Path);
    /// Создаёт новый файл, доступный только владельцу. Ошибка, если файл
    /// уже существует: чужой файл с таким именем не будет перезаписан.
    fn create_private(&mut self, path: &Path) -> Result<Box<dyn Write>, String>;
    /// Удаляет файл, если он есть. Используется для уборки временных файлов.
    fn remove(&mut self, path: &Path);
    /// Маска прав (umask) подключённого пользователя на сервере.
    fn umask(&mut self) -> Result<u32, String>;
    /// Выставляет права доступа.
    fn set_mode(&mut self, path: &Path, mode: u32) -> Result<(), String>;
    /// Отмечает, что дальше начинается замена, которую нельзя отменить: с этого
    /// места вызывающий обязан получить настоящий результат, а не «отменено».
    fn begin_commit(&mut self);
    /// Выполняет скрипт замены до конца, не обращая внимания на отмену.
    /// Возвращает код выхода, stdout и stderr.
    fn run_replace(&mut self, arguments: &[&str]) -> Result<(i32, String, String), String>;
}

/// Сумма SHA-256 в виде строчной шестнадцатеричной строки, как её печатает
/// `sha256sum` на сервере.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Проверяет путь, пришедший из интерфейса, и превращает его в путь на
/// сервере. Вызывается до открытия соединения: отказ не стоит обращения к
/// серверу.
///
/// Строка используется байт в байт. Пробел на краю имени — часть имени: после
/// обрезки удаление каталога `data␠` попало бы в соседний `data` (пункт 1.7
/// аудита). Пустой и относительный путь отклоняются: SFTP считал бы их от
/// домашнего каталога, и удаление пустого пути стёрло бы его содержимое.
/// Компоненты `.` и `..` отклоняются, чтобы путь называл ровно то, что видел
/// пользователь; интерфейс переход вверх считает сам.
pub(crate) fn remote_path(value: &str) -> Result<PathBuf, String> {
    if value.is_empty() {
        return Err("The remote path is empty".to_string());
    }
    if value.contains('\0') {
        return Err("The remote path contains a NUL byte".to_string());
    }
    // Проверка по строке, а не через `Path::is_absolute`: в Windows путь
    // `/var` абсолютным не считается.
    if !value.starts_with('/') {
        return Err(format!(
            "The remote path must be absolute, starting with a slash: {value}"
        ));
    }
    if value
        .split('/')
        .any(|component| component == "." || component == "..")
    {
        return Err(format!(
            "The remote path must be written out in full, without . or .. parts: {value}"
        ));
    }
    Ok(PathBuf::from(value))
}

/// Каталог ли это, судя по правам из ответа SFTP. Без прав в ответе считается,
/// что не каталог.
pub(crate) fn is_directory(perm: Option<u32>) -> bool {
    perm.is_some_and(|value| value & 0o170000 == 0o040000)
}

/// Читает файл с сервера целиком. Файл больше `limit` байт отклоняется, а не
/// обрезается: обрезанное содержимое нельзя ни править, ни сверять.
pub(crate) fn read_remote_bytes(
    sftp: &Sftp,
    path: &Path,
    limit: usize,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>, String> {
    let mut file = sftp
        .open(path)
        .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 128 * 1024];
    loop {
        ensure_not_cancelled(cancellation)?;
        let size = file
            .read(&mut buffer)
            .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        if size == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..size]);
        if bytes.len() > limit {
            return Err(format!(
                "{} is larger than {} MB",
                path.display(),
                limit / (1024 * 1024)
            ));
        }
    }
    Ok(bytes)
}

/// Имя закрытого каталога для загрузки. Случайная часть не даёт двум
/// одновременным записям столкнуться.
fn staging_dir_name() -> String {
    format!(".servmgrbox-{}", Uuid::new_v4())
}

/// Удаляет загрузку и её закрытый каталог. Копию прежнего содержимого не
/// трогает: если она есть, каталог останется, и её путь показан пользователю.
fn discard_staging(remote: &mut dyn Remote, dir: &Path) {
    remote.remove(&dir.join(UPLOAD_NAME));
    remote.remove_dir(dir);
}

/// Загружает новое содержимое через `fill` и ставит его на место `target`.
///
/// `fill` пишет содержимое и сообщает, по чему сервер его сверит. Если она
/// вернула ошибку или операция отменена, загрузка удаляется, а целевой файл
/// остаётся нетронутым. После начала подмены она выполняется до конца и
/// отмене не подлежит.
///
/// Существующий файл сохраняет свои права. `new_file_mode` — права файла,
/// которого раньше не было.
pub(crate) fn replace_file(
    remote: &mut dyn Remote,
    target: &Path,
    expected: &Expected,
    new_file_mode: NewFileMode,
    links: Links,
    fill: &mut dyn FnMut(&mut dyn Write) -> Result<Verify, String>,
) -> Result<ReplaceOutcome, String> {
    remote.check_cancelled()?;
    if target.file_name().is_none() {
        return Err("Choose a file to write".to_string());
    }
    // Скрипт переходит в каталог загрузки и видит цель оттуда: относительный
    // путь указал бы на файл внутри этого каталога, а не на настоящий.
    if !target.is_absolute() {
        return Err(format!(
            "{} is not an absolute path on the server",
            target.display()
        ));
    }
    let exists = remote.exists(target)?;
    match (expected, exists) {
        (Expected::Sha256(_), false) => return Ok(ReplaceOutcome::Changed { current: None }),
        (Expected::Absent, true) => return Ok(ReplaceOutcome::Exists),
        _ => {}
    }
    // Символическая ссылка раскрывается здесь, поэтому скрипт получает
    // настоящий файл и ссылка остаётся ссылкой. При `Links::Refuse` путь не
    // раскрывается вовсе: скрипт сам увидит ссылку и откажет, и между
    // проверкой и записью её уже не подменить.
    let real = if exists && links == Links::Follow {
        remote.realpath(target)?
    } else {
        target.to_path_buf()
    };

    let beside = real.with_file_name(staging_dir_name());
    let created_beside = remote.create_private_dir(&beside).and_then(|()| {
        if remote.is_private_dir(&beside) {
            Ok(())
        } else {
            // Файловая система не даёт закрыть каталог от других (vfat,
            // CIFS): держать в нём загрузку нельзя.
            remote.remove_dir(&beside);
            Err(format!(
                "A private upload directory cannot be made next to {}",
                real.display()
            ))
        }
    });
    let (dir, mode) = match created_beside {
        Ok(()) => (beside, "auto"),
        Err(beside_error) => {
            // Рядом с файлом загрузку положить нельзя: каталог недоступен для
            // записи или его нельзя закрыть. Тогда она кладётся в домашний
            // каталог, а целевой файл пишется на месте.
            let elsewhere = remote.home()?.join(staging_dir_name());
            match remote.create_private_dir(&elsewhere) {
                Ok(()) if remote.is_private_dir(&elsewhere) => (elsewhere, "inplace"),
                Ok(()) => {
                    remote.remove_dir(&elsewhere);
                    return Err(beside_error);
                }
                Err(_) => return Err(beside_error),
            }
        }
    };
    let staging = dir.join(UPLOAD_NAME);
    let mut writer = match remote.create_private(&staging) {
        Ok(writer) => writer,
        Err(error) => {
            remote.remove_dir(&dir);
            return Err(error);
        }
    };

    let filled = fill(writer.as_mut()).and_then(|verify| {
        writer
            .flush()
            .map_err(|error| format!("Could not finish the upload: {error}"))?;
        Ok(verify)
    });
    drop(writer);
    let verify = match filled.and_then(|verify| remote.check_cancelled().map(|()| verify)) {
        Ok(verify) => verify,
        Err(error) => {
            discard_staging(remote, &dir);
            return Err(error);
        }
    };

    // Права на случай, если файла нет. Новый файл создаёт тот же скрипт:
    // выставлять права и переименовывать по пути через SFTP нельзя, потому
    // что владелец каталога мог бы подставить вместо загрузки ссылку.
    let rights = match new_file_mode {
        NewFileMode::Private => Ok(0o600),
        NewFileMode::Umask => remote.umask().map(|umask| 0o666 & !umask),
    };
    let rights = match rights {
        Ok(rights) => format!("{rights:o}"),
        Err(error) => {
            discard_staging(remote, &dir);
            return Err(error);
        }
    };
    let expect_argument = match expected {
        Expected::Sha256(sum) => sum.clone(),
        Expected::Absent => "absent".to_string(),
        Expected::Any => "any".to_string(),
    };
    let verify_argument = match &verify {
        Verify::Sha256(sum) => format!("sha256:{sum}"),
        Verify::Size(size) => format!("size:{size}"),
    };
    let target_argument = real.to_string_lossy().to_string();
    let dir_argument = dir.to_string_lossy().to_string();
    remote.begin_commit();
    let result = remote.run_replace(&[
        &target_argument,
        &dir_argument,
        &expect_argument,
        &verify_argument,
        mode,
        &rights,
    ]);
    let outcome = match result {
        Ok((status, stdout, stderr)) => interpret(status, &stdout, &stderr),
        Err(error) => ReplaceOutcome::Unknown { message: error },
    };
    Ok(match outcome {
        // Скрипт убирает за собой сам. Повтор отсюда нужен на случай, когда
        // он не запускался или ему не хватило программ.
        ReplaceOutcome::Refused { .. }
        | ReplaceOutcome::Changed { .. }
        | ReplaceOutcome::Exists
        | ReplaceOutcome::Written { .. } => {
            discard_staging(remote, &dir);
            outcome
        }
        ReplaceOutcome::Unknown { message } => ReplaceOutcome::Unknown {
            // Что успел сделать скрипт, неизвестно. Если он писал в тот же
            // файл, прежнее содержимое лежит в копии.
            message: format!(
                "{message}. If the file was being rewritten in place, a copy of its previous content may be at {}",
                dir.join(BACKUP_NAME).display()
            ),
        },
        kept @ (ReplaceOutcome::Restored { .. } | ReplaceOutcome::Damaged { .. }) => kept,
    })
}

/// Переводит код выхода скрипта в исход записи. Текст сервера только
/// показывается пользователю и никогда не решает, что произошло.
pub(crate) fn interpret(status: i32, stdout: &str, stderr: &str) -> ReplaceOutcome {
    let stdout = stdout.trim();
    let said = |fallback: &str| {
        let message = sanitize_remote_message(stderr.trim());
        if message.is_empty() {
            fallback.to_string()
        } else {
            message
        }
    };
    match (status, stdout) {
        (0, "replaced") => ReplaceOutcome::Written { in_place: false },
        (0, "inplace") => ReplaceOutcome::Written { in_place: true },
        (10, "missing") => ReplaceOutcome::Changed { current: None },
        (10, "exists") => ReplaceOutcome::Exists,
        (10, sum) if sum.len() == 64 && sum.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            ReplaceOutcome::Changed {
                current: Some(sum.to_ascii_lowercase()),
            }
        }
        (11, _) => ReplaceOutcome::Refused {
            reason: WriteRefusal::MissingProgram,
            message: said("The server is missing a program needed to write files safely"),
        },
        (12, _) => ReplaceOutcome::Refused {
            reason: WriteRefusal::UploadIncomplete,
            message: said("The upload did not arrive whole"),
        },
        (13, _) => ReplaceOutcome::Refused {
            reason: WriteRefusal::BackupFailed,
            message: said("Could not save a backup copy before writing"),
        },
        (14, backup) if !backup.is_empty() => ReplaceOutcome::Restored {
            backup: sanitize_remote_message(backup),
        },
        (15, backup) if !backup.is_empty() => ReplaceOutcome::Damaged {
            backup: sanitize_remote_message(backup),
        },
        (16, _) => ReplaceOutcome::Refused {
            reason: WriteRefusal::NotWritten,
            message: said("The file could not be written"),
        },
        // Оболочка отвергла скрипт, не выполнив из него ничего.
        (2, "") => ReplaceOutcome::Refused {
            reason: WriteRefusal::ScriptRejected,
            message: "The server could not run the write script".to_string(),
        },
        _ => ReplaceOutcome::Unknown {
            message: said("The server did not report whether the file was written"),
        },
    }
}

/// Читает файл с сервера от имени пользователя соединения. `None` — файла нет.
pub(crate) fn read_optional(
    client: &SshClient,
    path: &Path,
    limit: usize,
) -> Result<Option<Vec<u8>>, String> {
    let sftp = client.sftp()?;
    if let Err(error) = sftp.stat(path) {
        if error.code() == ErrorCode::SFTP(SFTP_NO_SUCH_FILE) {
            return Ok(None);
        }
    }
    read_remote_bytes(&sftp, path, limit, client.cancellation_token().as_ref()).map(Some)
}

/// Заменяет файл, менять который может только root. Содержимое идёт через stdin
/// и ложится в закрытый каталог рядом с целью (`scripts/stage_upload.sh`), а
/// проверяет и подменяет его тот же скрипт, что и у остальных файлов. Каталог
/// цели должен принадлежать root.
///
/// Новый файл получает права `0644`: так пишут настройки в `/etc`. Отмены не
/// слушает. Ошибка — только служебный вопрос приложения; потерянный ответ —
/// исход `Unknown`.
pub(crate) fn replace_as_root(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    target: &Path,
    expected: &Expected,
    contents: &[u8],
) -> Result<ReplaceOutcome, String> {
    let expect = match expected {
        Expected::Any => "any",
        Expected::Sha256(sum) => sum,
        Expected::Absent => "absent",
    };
    let verify = format!("sha256:{}", sha256_hex(contents));
    let answer = run_root_script_with_data(
        client,
        profile,
        store,
        &format!("{STAGE_SCRIPT}\n{REPLACE_SCRIPT}"),
        &[&target.to_string_lossy(), expect, &verify, "644"],
        contents,
        LONG_COMMAND_TIMEOUT,
    );
    match answer {
        Ok(output) => Ok(interpret(output.exit_code, &output.stdout, &output.stderr)),
        Err(error) if is_control_error(&error) => Err(error),
        Err(error) => Ok(ReplaceOutcome::Unknown {
            message: error_text(&error),
        }),
    }
}

/// Текст ошибки для записи, которая не удалась, для вызывающих, которые
/// сообщают обычные ошибки. `None`, если содержимое записано.
pub(crate) fn write_failure(path: &Path, outcome: &ReplaceOutcome) -> Option<String> {
    let path = path.display();
    Some(match outcome {
        ReplaceOutcome::Written { .. } => return None,
        ReplaceOutcome::Changed { current: Some(_) } => {
            format!("{path} changed on the server, so it was not replaced")
        }
        ReplaceOutcome::Changed { current: None } => {
            format!("{path} was deleted on the server, so it was not written")
        }
        ReplaceOutcome::Exists => format!("{path} already exists on the server"),
        ReplaceOutcome::Refused { message, .. } => {
            format!("{path} was not written: {message}")
        }
        ReplaceOutcome::Restored { backup } => format!(
            "Writing {path} failed part-way and its previous content was put back. A copy of it was left at {backup}"
        ),
        ReplaceOutcome::Damaged { backup } => format!(
            "Writing {path} failed part-way and its previous content could not be put back. It survives only in {backup}"
        ),
        ReplaceOutcome::Unknown { message } => format!(
            "The connection dropped while {path} was being replaced, so it is not known whether it was written. Check it on the server. ({message})"
        ),
    })
}

/// Реализация `Remote` поверх живого SSH-соединения.
pub(crate) struct SshRemote<'a> {
    client: &'a mut SshClient,
    sftp: Sftp,
}

impl<'a> SshRemote<'a> {
    /// Открывает подсистему SFTP на уже установленном соединении.
    pub(crate) fn new(client: &'a mut SshClient) -> Result<Self, String> {
        let sftp = client.sftp()?;
        Ok(Self { client, sftp })
    }

    /// Является ли путь символической ссылкой. Пути, которого нет, ссылкой
    /// не считается.
    pub(crate) fn is_link(&mut self, path: &Path) -> Result<bool, String> {
        match self.sftp.lstat(path) {
            Ok(stat) => Ok(stat.file_type().is_symlink()),
            Err(error) if error.code() == ErrorCode::SFTP(SFTP_NO_SUCH_FILE) => Ok(false),
            Err(error) => Err(format!("Could not look up {}: {error}", path.display())),
        }
    }

    /// Канал SFTP этого соединения, для чтения файлов и работы с каталогами.
    pub(crate) fn sftp(&self) -> &Sftp {
        &self.sftp
    }

    /// Выполняет POSIX-скрипт на сервере до конца, не обращая внимания на
    /// отмену: скрипт, остановленный посередине, оставил бы работу
    /// незавершённой. Возвращает код выхода, stdout и stderr.
    pub(crate) fn run_script(
        &mut self,
        script: &str,
        arguments: &[&str],
    ) -> Result<(i32, String, String), String> {
        self.run_script_within(script, arguments, LONG_COMMAND_TIMEOUT)
    }

    /// То же, что `run_script`, но с заданным сроком молчания скрипта. Скрипт
    /// замены ничего не печатает, пока считает суммы и переписывает файл,
    /// поэтому для большого файла обычного срока не хватает.
    fn run_script_within(
        &mut self,
        script: &str,
        arguments: &[&str],
        idle_timeout: Duration,
    ) -> Result<(i32, String, String), String> {
        let command = posix_script_command("env LC_ALL=C sh -s", arguments);
        let output = self.client.exec_raw(
            &command,
            Some(script.as_bytes()),
            Some(SCRIPT_OUTPUT_LIMIT),
            idle_timeout,
            false,
        )?;
        Ok((
            output.exit_code,
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        ))
    }
}

/// Сколько ждать молчащий скрипт замены для загрузки такого размера.
///
/// При записи в тот же файл скрипт несколько раз читает и переписывает файл
/// целиком и всё это время молчит. К обычному сроку добавляется секунда на
/// каждый мебибайт: это запас для медленного диска, а не оценка скорости.
/// Преждевременный отказ хуже долгого ожидания: приложение сообщило бы
/// «результат неизвестен», пока сервер ещё пишет файл.
fn script_timeout(upload_size: u64) -> Duration {
    LONG_COMMAND_TIMEOUT + Duration::from_secs(upload_size / (1024 * 1024))
}

impl Remote for SshRemote<'_> {
    fn check_cancelled(&self) -> Result<(), String> {
        self.client.check_cancelled()
    }

    fn exists(&mut self, path: &Path) -> Result<bool, String> {
        match self.sftp.lstat(path) {
            Ok(_) => Ok(true),
            Err(error) if error.code() == ErrorCode::SFTP(SFTP_NO_SUCH_FILE) => Ok(false),
            Err(error) => Err(format!("Could not look up {}: {error}", path.display())),
        }
    }

    fn realpath(&mut self, path: &Path) -> Result<PathBuf, String> {
        self.sftp
            .realpath(path)
            .map_err(|error| format!("Could not resolve {}: {error}", path.display()))
    }

    fn home(&mut self) -> Result<PathBuf, String> {
        self.sftp
            .realpath(Path::new("."))
            .map_err(|error| format!("Could not find the home directory: {error}"))
    }

    fn create_private_dir(&mut self, path: &Path) -> Result<(), String> {
        // Права задаются только при создании. Менять их потом по пути
        // нельзя: владелец родительского каталога мог бы подставить ссылку.
        // Бит setgid и группу каталог наследует от родителя сам.
        self.sftp
            .mkdir(path, 0o700)
            .map_err(|error| format!("Could not write next to {}: {error}", path.display()))
    }

    fn is_private_dir(&mut self, path: &Path) -> bool {
        // Проверка по пути годится только для выбора способа записи: сам
        // скрипт проверяет каталог ещё раз, уже находясь внутри него.
        self.sftp.lstat(path).is_ok_and(|stat| {
            stat.is_dir() && matches!(stat.perm.map(|perm| perm & 0o7777), Some(0o700 | 0o2700))
        })
    }

    fn remove_dir(&mut self, path: &Path) {
        let _ = self.sftp.rmdir(path);
    }

    fn umask(&mut self) -> Result<u32, String> {
        self.client.umask()
    }

    fn begin_commit(&mut self) {
        self.client.mark_committed();
    }

    fn create_private(&mut self, path: &Path) -> Result<Box<dyn Write>, String> {
        self.sftp
            .open_mode(
                path,
                OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
                0o600,
                OpenType::File,
            )
            .map(|file| Box::new(file) as Box<dyn Write>)
            .map_err(|error| format!("Could not write next to {}: {error}", path.display()))
    }

    fn remove(&mut self, path: &Path) {
        let _ = self.sftp.unlink(path);
    }

    fn set_mode(&mut self, path: &Path, mode: u32) -> Result<(), String> {
        self.sftp
            .setstat(
                path,
                FileStat {
                    size: None,
                    uid: None,
                    gid: None,
                    perm: Some(mode),
                    atime: None,
                    mtime: None,
                },
            )
            .map_err(|error| format!("Could not set permissions on {}: {error}", path.display()))
    }

    fn run_replace(&mut self, arguments: &[&str]) -> Result<(i32, String, String), String> {
        // Второй аргумент скрипта — каталог загрузки. Размер нужен только для
        // срока ожидания; если его не узнать, действует обычный срок.
        let size = arguments
            .get(1)
            .and_then(|dir| self.sftp.stat(&Path::new(dir).join(UPLOAD_NAME)).ok())
            .and_then(|stat| stat.size)
            .unwrap_or(0);
        self.run_script_within(REPLACE_SCRIPT, arguments, script_timeout(size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    const SUM: &str = "9f86d081884c7d659a2feae0c3f8cf5a1b9eb0d4a6f1c0e2b7c3d5e6f7a8b9c0";

    /// Сервер в памяти, который записывает каждый вызов по порядку.
    #[derive(Default)]
    struct Fake {
        calls: Vec<String>,
        files: Rc<RefCell<HashMap<PathBuf, Vec<u8>>>>,
        dirs: Vec<PathBuf>,
        umask: u32,
        cancel_after_upload: Rc<RefCell<bool>>,
        cancelled: Rc<RefCell<bool>>,
        unwritable_dirs: Vec<PathBuf>,
        /// Каталоги на файловой системе, где права задаёт монтирование.
        unprotectable_dirs: Vec<PathBuf>,
        upload_refused: bool,
        script: Option<Result<(i32, String, String), String>>,
    }

    /// Файл подставного сервера: пишет в общую таблицу файлов.
    struct FakeFile {
        path: PathBuf,
        files: Rc<RefCell<HashMap<PathBuf, Vec<u8>>>>,
    }

    impl Write for FakeFile {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.files
                .borrow_mut()
                .entry(self.path.clone())
                .or_default()
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Fake {
        /// Сервер с одним существующим файлом.
        fn with_file(path: &str, content: &[u8]) -> Self {
            let fake = Fake::default();
            fake.files
                .borrow_mut()
                .insert(PathBuf::from(path), content.to_vec());
            fake
        }

        /// Сколько временных файлов и каталогов осталось на сервере.
        fn staging_files(&self) -> usize {
            self.files
                .borrow()
                .keys()
                .filter(|path| path.to_string_lossy().contains("servmgrbox"))
                .count()
                + self.dirs.len()
        }

        /// Первый вызов с таким названием, целиком.
        fn call(&self, kind: &str) -> &str {
            self.calls
                .iter()
                .find(|call| call.split(' ').next() == Some(kind))
                .unwrap_or_else(|| panic!("no {kind} call in {:?}", self.calls))
        }

        /// Названия вызовов без аргументов, для проверки порядка.
        fn kinds(&self) -> Vec<&str> {
            self.calls
                .iter()
                .map(|call| call.split(' ').next().unwrap_or_default())
                .collect()
        }
    }

    impl Remote for Fake {
        fn check_cancelled(&self) -> Result<(), String> {
            if *self.cancelled.borrow() {
                Err("Operation cancelled".to_string())
            } else {
                Ok(())
            }
        }
        fn exists(&mut self, path: &Path) -> Result<bool, String> {
            self.calls.push(format!("exists {}", path.display()));
            Ok(self.files.borrow().contains_key(path))
        }
        fn realpath(&mut self, path: &Path) -> Result<PathBuf, String> {
            self.calls.push(format!("realpath {}", path.display()));
            Ok(if path == Path::new("/etc/link") {
                PathBuf::from("/srv/real/conf")
            } else {
                path.to_path_buf()
            })
        }
        fn home(&mut self) -> Result<PathBuf, String> {
            self.calls.push("home".to_string());
            Ok(PathBuf::from("/home/deploy"))
        }
        fn create_private_dir(&mut self, path: &Path) -> Result<(), String> {
            self.calls.push(format!("mkdir {}", path.display()));
            if self
                .unwritable_dirs
                .iter()
                .any(|dir| path.parent() == Some(dir.as_path()))
            {
                return Err("Permission denied".to_string());
            }
            self.dirs.push(path.to_path_buf());
            Ok(())
        }
        fn is_private_dir(&mut self, path: &Path) -> bool {
            !self
                .unprotectable_dirs
                .iter()
                .any(|dir| path.parent() == Some(dir.as_path()))
        }
        fn remove_dir(&mut self, path: &Path) {
            self.calls.push(format!("rmdir {}", path.display()));
            // Как на сервере: непустой каталог не удаляется.
            if !self
                .files
                .borrow()
                .keys()
                .any(|file| file.starts_with(path))
            {
                self.dirs.retain(|dir| dir != path);
            }
        }
        fn umask(&mut self) -> Result<u32, String> {
            self.calls.push("umask".to_string());
            Ok(self.umask)
        }
        fn begin_commit(&mut self) {
            self.calls.push("commit".to_string());
        }
        fn create_private(&mut self, path: &Path) -> Result<Box<dyn Write>, String> {
            self.calls.push(format!("create {}", path.display()));
            if self.upload_refused {
                return Err("No space left on device".to_string());
            }
            self.files
                .borrow_mut()
                .insert(path.to_path_buf(), Vec::new());
            Ok(Box::new(FakeFile {
                path: path.to_path_buf(),
                files: self.files.clone(),
            }))
        }
        fn remove(&mut self, path: &Path) {
            self.calls.push(format!("remove {}", path.display()));
            self.files.borrow_mut().remove(path);
        }
        fn set_mode(&mut self, path: &Path, mode: u32) -> Result<(), String> {
            self.calls.push(format!("mode {mode:o} {}", path.display()));
            Ok(())
        }
        fn run_replace(&mut self, arguments: &[&str]) -> Result<(i32, String, String), String> {
            self.calls.push(format!("script {}", arguments.join(" ")));
            self.script
                .clone()
                .unwrap_or_else(|| Ok((0, "replaced\n".to_string(), String::new())))
        }
    }

    /// Загружает три байта «new», при необходимости отменяя операцию после
    /// загрузки.
    fn upload(fake: &mut Fake, target: &str, expected: Expected) -> Result<ReplaceOutcome, String> {
        let cancel = fake.cancel_after_upload.clone();
        let cancelled = fake.cancelled.clone();
        replace_file(
            fake,
            Path::new(target),
            &expected,
            NewFileMode::Umask,
            Links::Follow,
            &mut |writer| {
                writer
                    .write_all(b"new")
                    .map_err(|error| error.to_string())?;
                if *cancel.borrow() {
                    *cancelled.borrow_mut() = true;
                }
                Ok(Verify::Size(3))
            },
        )
    }

    /// Каждый код выхода скрипта замены превращается в свой исход.
    #[test]
    fn every_exit_status_has_its_outcome() {
        assert_eq!(
            interpret(0, "replaced\n", ""),
            ReplaceOutcome::Written { in_place: false }
        );
        assert_eq!(
            interpret(0, "inplace\n", ""),
            ReplaceOutcome::Written { in_place: true }
        );
        assert_eq!(
            interpret(10, "missing\n", ""),
            ReplaceOutcome::Changed { current: None }
        );
        assert_eq!(interpret(10, "exists\n", ""), ReplaceOutcome::Exists);
        assert_eq!(
            interpret(10, &format!("{SUM}\n"), ""),
            ReplaceOutcome::Changed {
                current: Some(SUM.to_string())
            }
        );
        // Причину отказа называет код выхода, а текст остаётся объяснением:
        // в нём могут стоять слова другой причины.
        for (status, reason) in [
            (11, WriteRefusal::MissingProgram),
            (12, WriteRefusal::UploadIncomplete),
            (13, WriteRefusal::BackupFailed),
            (16, WriteRefusal::NotWritten),
        ] {
            assert_eq!(
                interpret(status, "", "The upload did not arrive whole\n"),
                ReplaceOutcome::Refused {
                    reason,
                    message: "The upload did not arrive whole".to_string()
                },
                "status {status}"
            );
        }
        assert!(matches!(
            interpret(2, "", "sh: syntax error"),
            ReplaceOutcome::Refused {
                reason: WriteRefusal::ScriptRejected,
                ..
            }
        ));
        assert_eq!(
            interpret(14, "/srv/.f.bak\n", ""),
            ReplaceOutcome::Restored {
                backup: "/srv/.f.bak".to_string()
            }
        );
        assert_eq!(
            interpret(15, "/srv/.f.bak\n", ""),
            ReplaceOutcome::Damaged {
                backup: "/srv/.f.bak".to_string()
            }
        );
    }

    /// Код 0 без слова `replaced` успехом не считается.
    #[test]
    fn success_needs_the_word_the_script_prints() {
        // Скрипт, обрезанный после тела функции, выходит с кодом 0 и ничего
        // не печатает.
        assert!(matches!(
            interpret(0, "", ""),
            ReplaceOutcome::Unknown { .. }
        ));
        assert!(matches!(
            interpret(0, "ok", ""),
            ReplaceOutcome::Unknown { .. }
        ));
    }

    /// Неизвестный код выхода даёт исход «неизвестно», а не успех.
    #[test]
    fn unexpected_statuses_are_unknown_not_success() {
        for status in [1, 137, 143, 255, -1] {
            assert!(
                matches!(
                    interpret(status, "replaced", ""),
                    ReplaceOutcome::Unknown { .. }
                ),
                "status {status}"
            );
        }
        assert!(matches!(
            interpret(10, "not a checksum", ""),
            ReplaceOutcome::Unknown { .. }
        ));
        assert!(matches!(
            interpret(14, "", ""),
            ReplaceOutcome::Unknown { .. }
        ));
        assert!(matches!(
            interpret(2, "", "syntax error"),
            ReplaceOutcome::Refused { .. }
        ));
    }

    /// Текст с сервера не может подделать служебную отметку в ответе скрипта.
    #[test]
    fn server_text_cannot_forge_a_control_marker() {
        let outcome = interpret(16, "", "HOST_KEY_MISMATCH:{}");
        assert_eq!(
            outcome,
            ReplaceOutcome::Refused {
                reason: WriteRefusal::NotWritten,
                message: "{}".to_string()
            }
        );
    }

    /// Обрыв связи во время замены даёт исход «неизвестно» с путём к копии.
    #[test]
    fn a_lost_connection_during_the_swap_is_unknown() {
        let mut fake = Fake::with_file("/etc/app.conf", b"old");
        fake.script = Some(Err("Could not read remote output: closed".to_string()));
        let outcome = upload(&mut fake, "/etc/app.conf", Expected::Any).unwrap();
        let ReplaceOutcome::Unknown { message } = outcome else {
            panic!("expected an unknown outcome, got {outcome:?}");
        };
        // Сообщение называет, где может лежать копия прежнего содержимого,
        // и загрузка не убирается: скрипт мог ещё работать.
        assert!(message.contains("/etc/.servmgrbox-"));
        assert!(message.ends_with("/backup.servmgrbox"));
        assert!(!fake.kinds().contains(&"rmdir"));
    }

    /// Замена сначала загружает содержимое, затем один раз запускает скрипт.
    #[test]
    fn replace_uploads_then_runs_the_script_once() {
        let mut fake = Fake::with_file("/etc/app.conf", b"old");
        let outcome = upload(
            &mut fake,
            "/etc/app.conf",
            Expected::Sha256(SUM.to_string()),
        )
        .unwrap();
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: false });
        assert_eq!(
            fake.kinds(),
            [
                "exists", "realpath", "mkdir", "create", "umask", "commit", "script", "remove",
                "rmdir"
            ]
        );
        let script = fake.call("script");
        assert!(script.starts_with("script /etc/app.conf /etc/.servmgrbox-"));
        assert!(script.ends_with(&format!(" {SUM} size:3 auto 666")));
        assert!(fake.call("create").ends_with("/upload.servmgrbox"));
        assert_eq!(fake.staging_files(), 0);
    }

    /// Редактор раскрывает ссылку до загрузки, чтобы каталог загрузки лёг рядом с настоящим файлом.
    #[test]
    fn a_symlink_is_resolved_before_staging() {
        let mut fake = Fake::with_file("/etc/link", b"old");
        upload(&mut fake, "/etc/link", Expected::Any).unwrap();
        assert!(fake
            .call("mkdir")
            .starts_with("mkdir /srv/real/.servmgrbox-"));
        assert!(fake
            .call("script")
            .starts_with("script /srv/real/conf /srv/real/.servmgrbox-"));
    }

    /// Отмена во время загрузки убирает каталог загрузки и не запускает скрипт.
    #[test]
    fn cancelling_during_the_upload_removes_staging_and_skips_the_script() {
        let mut fake = Fake::with_file("/etc/app.conf", b"old");
        *fake.cancel_after_upload.borrow_mut() = true;
        let error = upload(&mut fake, "/etc/app.conf", Expected::Any).unwrap_err();
        assert_eq!(error, "Operation cancelled");
        assert_eq!(
            fake.kinds(),
            ["exists", "realpath", "mkdir", "create", "remove", "rmdir"]
        );
        assert_eq!(fake.staging_files(), 0);
        assert_eq!(fake.files.borrow()[Path::new("/etc/app.conf")], b"old");
    }

    /// Сбой загрузки не оставляет каталог загрузки на сервере.
    #[test]
    fn a_failed_upload_removes_staging() {
        let mut fake = Fake::with_file("/etc/app.conf", b"old");
        let result = replace_file(
            &mut fake,
            Path::new("/etc/app.conf"),
            &Expected::Any,
            NewFileMode::Umask,
            Links::Follow,
            &mut |_| Err("No space left on device".to_string()),
        );
        assert_eq!(result.unwrap_err(), "No space left on device");
        assert_eq!(
            fake.kinds(),
            ["exists", "realpath", "mkdir", "create", "remove", "rmdir"]
        );
        assert_eq!(fake.staging_files(), 0);
    }

    /// Если ожидаемого файла нет, исход «изменён» выдаётся без загрузки.
    #[test]
    fn a_missing_file_is_reported_as_changed_without_uploading() {
        let mut fake = Fake::default();
        let outcome = upload(&mut fake, "/etc/gone", Expected::Sha256(SUM.to_string())).unwrap();
        assert_eq!(outcome, ReplaceOutcome::Changed { current: None });
        assert_eq!(fake.kinds(), ["exists"]);
    }

    /// Новый файл создаёт скрипт, а не операции SFTP по пути.
    #[test]
    fn a_new_file_is_created_by_the_script_not_by_path_operations() {
        let mut fake = Fake::default();
        let outcome = upload(&mut fake, "/srv/new.txt", Expected::Absent).unwrap();
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: false });
        // Права и переименование по пути через SFTP мог бы перенаправить
        // владелец каталога, поэтому после загрузки остаётся только скрипт.
        // Отметка о начатой замене стоит до него: отмена уже не скроет исход.
        assert_eq!(
            fake.kinds(),
            ["exists", "mkdir", "create", "umask", "commit", "script", "remove", "rmdir"]
        );
        let script = fake.call("script");
        assert!(script.starts_with("script /srv/new.txt /srv/.servmgrbox-"));
        assert!(script.ends_with(" absent size:3 auto 666"));
        assert_eq!(fake.staging_files(), 0);
    }

    /// Создание нового файла не заменяет существующий.
    #[test]
    fn creating_never_replaces_an_existing_file() {
        let mut fake = Fake::with_file("/srv/taken.txt", b"theirs");
        let outcome = upload(&mut fake, "/srv/taken.txt", Expected::Absent).unwrap();
        assert_eq!(outcome, ReplaceOutcome::Exists);
        assert_eq!(fake.kinds(), ["exists"]);

        // Файл появляется между проверкой и созданием: скрипт отказывает.
        let mut fake = Fake {
            script: Some(Ok((10, "exists\n".to_string(), String::new()))),
            ..Fake::default()
        };
        let outcome = upload(&mut fake, "/srv/race.txt", Expected::Absent).unwrap();
        assert_eq!(outcome, ReplaceOutcome::Exists);
        assert_eq!(fake.staging_files(), 0);
    }

    /// В каталоге без права записи загрузка идёт через домашний каталог, файл пишется на месте.
    #[test]
    fn an_unwritable_directory_stages_in_home_and_writes_in_place() {
        let mut fake = Fake::with_file("/etc/app.conf", b"old");
        fake.unwritable_dirs.push(PathBuf::from("/etc"));
        fake.script = Some(Ok((0, "inplace\n".to_string(), String::new())));
        let outcome = upload(&mut fake, "/etc/app.conf", Expected::Any).unwrap();
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: true });
        assert_eq!(
            fake.kinds(),
            [
                "exists", "realpath", "mkdir", "home", "mkdir", "create", "umask", "commit",
                "script", "remove", "rmdir"
            ]
        );
        let script = fake.call("script");
        assert!(script.starts_with("script /etc/app.conf /home/deploy/.servmgrbox-"));
        assert!(script.ends_with(" any size:3 inplace 666"));
        assert_eq!(fake.staging_files(), 0);
    }

    /// Загрузка не раскрывает ссылку: отказать должен скрипт, видящий её сам.
    #[test]
    fn an_upload_does_not_resolve_a_link_so_the_script_can_refuse_it() {
        // Редактор раскрывает ссылку и пишет в её цель...
        let mut fake = Fake::with_file("/etc/link", b"old");
        upload(&mut fake, "/etc/link", Expected::Any).unwrap();
        assert!(fake.kinds().contains(&"realpath"));

        // ...а загрузка отдаёт скрипту исходный путь: тот увидит ссылку сам,
        // и между проверкой и записью её уже не подменить.
        let mut fake = Fake::with_file("/etc/link", b"old");
        replace_file(
            &mut fake,
            Path::new("/etc/link"),
            &Expected::Any,
            NewFileMode::Umask,
            Links::Refuse,
            &mut |writer| {
                writer
                    .write_all(b"new")
                    .map_err(|error| error.to_string())?;
                Ok(Verify::Size(3))
            },
        )
        .unwrap();
        assert!(!fake.kinds().contains(&"realpath"));
        assert!(fake
            .call("script")
            .starts_with("script /etc/link /etc/.servmgrbox-"));
    }

    /// Если каталог рядом с файлом нельзя закрыть от других, загрузка идёт через домашний каталог.
    #[test]
    fn a_filesystem_that_cannot_hide_a_directory_stages_in_home() {
        // vfat или CIFS: права задаёт монтирование, каталог рядом с файлом
        // виден всем. Загрузка уходит в домашний каталог.
        let mut fake = Fake::with_file("/boot/config.txt", b"old");
        fake.unprotectable_dirs.push(PathBuf::from("/boot"));
        fake.script = Some(Ok((0, "inplace\n".to_string(), String::new())));
        let outcome = upload(&mut fake, "/boot/config.txt", Expected::Any).unwrap();
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: true });
        let script = fake.call("script");
        assert!(script.starts_with("script /boot/config.txt /home/deploy/.servmgrbox-"));
        assert!(script.ends_with(" any size:3 inplace 666"));
        assert_eq!(fake.staging_files(), 0);

        // Так же создаётся и новый файл.
        let mut fake = Fake::default();
        fake.unprotectable_dirs.push(PathBuf::from("/boot"));
        upload(&mut fake, "/boot/new.txt", Expected::Absent).unwrap();
        assert!(fake.call("script").ends_with(" absent size:3 inplace 666"));
    }

    /// Права нового файла: по umask сервера для загрузки и только владельцу для редактора.
    #[test]
    fn a_new_file_follows_the_server_umask_or_stays_private() {
        let mut fake = Fake {
            umask: 0o022,
            ..Fake::default()
        };
        upload(&mut fake, "/srv/a.txt", Expected::Absent).unwrap();
        assert!(fake.call("script").ends_with(" 644"));

        let mut fake = Fake {
            umask: 0o077,
            ..Fake::default()
        };
        upload(&mut fake, "/srv/a.txt", Expected::Absent).unwrap();
        assert!(fake.call("script").ends_with(" 600"));

        let mut fake = Fake::default();
        replace_file(
            &mut fake,
            Path::new("/srv/a.txt"),
            &Expected::Absent,
            NewFileMode::Private,
            Links::Follow,
            &mut |writer| {
                writer
                    .write_all(b"new")
                    .map_err(|error| error.to_string())?;
                Ok(Verify::Size(3))
            },
        )
        .unwrap();
        assert!(fake.call("script").ends_with(" 600"));
        assert!(!fake.kinds().contains(&"umask"));
        // Права по пути не меняются ни в одном из случаев.
        assert!(!fake.kinds().contains(&"mode"));
    }

    /// После отказа скрипта каталог загрузки убирается.
    #[test]
    fn a_refusal_leaves_no_staging_behind() {
        // Код 11: на сервере нет нужной программы. Код 2 без вывода: оболочка
        // не выполнила скрипт. В обоих случаях скрипт мог не убрать за собой.
        for refusal in [(11, "The server has no sha256sum command\n"), (2, "")] {
            let mut fake = Fake::with_file("/etc/app.conf", b"old");
            fake.script = Some(Ok((refusal.0, String::new(), refusal.1.to_string())));
            let outcome = upload(&mut fake, "/etc/app.conf", Expected::Any).unwrap();
            assert!(
                matches!(outcome, ReplaceOutcome::Refused { .. }),
                "{refusal:?}"
            );
            assert_eq!(fake.staging_files(), 0, "{refusal:?}");
        }
    }

    /// Если файл загрузки не удалось создать, каталог для него удаляется.
    #[test]
    fn an_upload_that_cannot_start_removes_its_directory() {
        let mut fake = Fake::with_file("/etc/app.conf", b"old");
        fake.upload_refused = true;
        let error = upload(&mut fake, "/etc/app.conf", Expected::Any).unwrap_err();
        assert_eq!(error, "No space left on device");
        assert_eq!(fake.staging_files(), 0);
    }

    /// Копию прежнего содержимого, оставленную скриптом, уборка не трогает.
    #[test]
    fn a_backup_left_by_the_script_is_not_removed() {
        for status in [14, 15] {
            let mut fake = Fake::with_file("/etc/app.conf", b"old");
            fake.script = Some(Ok((
                status,
                "/etc/.servmgrbox-1/backup.servmgrbox\n".to_string(),
                String::new(),
            )));
            upload(&mut fake, "/etc/app.conf", Expected::Any).unwrap();
            assert!(!fake.kinds().contains(&"rmdir"), "status {status}");
        }
    }

    /// Срок ожидания скрипта растёт с размером загрузки и не бывает меньше обычного.
    #[test]
    fn a_large_upload_gets_more_time_for_the_script() {
        assert_eq!(script_timeout(0), LONG_COMMAND_TIMEOUT);
        assert_eq!(script_timeout(1024 * 1024 - 1), LONG_COMMAND_TIMEOUT);
        assert_eq!(
            script_timeout(4 * 1024 * 1024 * 1024),
            LONG_COMMAND_TIMEOUT + Duration::from_secs(4096)
        );
    }

    /// Относительный путь отклоняется до загрузки: скрипт увидел бы его из каталога загрузки.
    #[test]
    fn a_relative_target_is_refused_before_anything_is_uploaded() {
        let mut remote = Fake::default();
        let error = replace_file(
            &mut remote,
            Path::new("data/app.conf"),
            &Expected::Any,
            NewFileMode::Umask,
            Links::Refuse,
            &mut |_| Ok(Verify::Size(0)),
        )
        .unwrap_err();
        assert!(error.contains("not an absolute path"), "{error}");
        assert!(remote.calls.is_empty(), "{:?}", remote.calls);
    }

    /// Контрольная сумма записывается строчными шестнадцатеричными цифрами, как у `sha256sum`.
    #[test]
    fn checksums_are_lowercase_hex() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// Обычный абсолютный путь проходит без изменений.
    #[test]
    fn an_absolute_path_is_kept_as_it_is() {
        assert_eq!(remote_path("/etc/hosts"), Ok(PathBuf::from("/etc/hosts")));
        assert_eq!(remote_path("/"), Ok(PathBuf::from("/")));
    }

    /// Пробелы на краях имени остаются: иначе действие попало бы в соседний файл.
    #[test]
    fn spaces_at_the_edges_of_a_path_are_kept() {
        assert_eq!(remote_path("/srv/data "), Ok(PathBuf::from("/srv/data ")));
        assert_eq!(remote_path("/srv/ data"), Ok(PathBuf::from("/srv/ data")));
        assert!(remote_path(" /srv/data").is_err());
    }

    /// Пустой и относительный путь SFTP считал бы от домашнего каталога.
    #[test]
    fn an_empty_or_relative_path_is_refused() {
        assert!(remote_path("").is_err());
        assert!(remote_path("etc/hosts").is_err());
        assert!(remote_path("~/notes").is_err());
        assert!(remote_path(".").is_err());
    }

    /// Путь с `.` или `..` называет не то, что видел пользователь.
    #[test]
    fn a_path_with_dot_parts_is_refused() {
        assert!(remote_path("/var/www/..").is_err());
        assert!(remote_path("/var/../etc").is_err());
        assert!(remote_path("/var/./www").is_err());
        assert!(remote_path("/var/www/.").is_err());
        // Имя, которое только начинается с точек, обычное.
        assert_eq!(remote_path("/srv/..data"), Ok(PathBuf::from("/srv/..data")));
        assert_eq!(remote_path("/srv/.env"), Ok(PathBuf::from("/srv/.env")));
    }

    /// Нулевой байт обрезал бы путь на стороне сервера.
    #[test]
    fn a_path_with_a_nul_byte_is_refused() {
        assert!(remote_path("/srv/a\0b").is_err());
    }

    /// Каталог определяется по типу в правах; без прав это не каталог.
    #[test]
    fn a_directory_is_told_by_its_mode() {
        assert!(is_directory(Some(0o040755)));
        assert!(!is_directory(Some(0o100644)));
        assert!(!is_directory(Some(0o120777)));
        assert!(!is_directory(None));
    }
}

/// Сквозные тесты на настоящем sshd. Им нужны одноразовые серверы:
///
/// ```text
/// ./scripts/alpine-ssh-test-servers.sh up
/// cargo test --manifest-path src-tauri/Cargo.toml -- --ignored live
/// ```
#[cfg(test)]
pub(crate) mod live_tests {
    use super::*;

    /// Очередь к `sbx-alpine-fw`: тесты файрвола временно закрывают на нём SSH,
    /// поэтому все живые тесты на этом сервере идут по одному.
    static FIREWALL_SERVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Ждёт своей очереди к серверу с файрволом. Упавший тест очередь не ломает.
    pub(crate) fn firewall_server_turn() -> std::sync::MutexGuard<'static, ()> {
        let turn = FIREWALL_SERVER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        crate::ssh::live_tests::forget_connections(2224);
        turn
    }

    /// Подключается к первому тестовому серверу под root.
    pub(crate) fn connect() -> SshClient {
        SshClient::connect_for_tests("127.0.0.1:2221", "root", "servmgrbox123")
            .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up")
    }

    /// Чистый каталог на сервере и пользователь `app`, отличный от root.
    pub(crate) fn workspace(client: &mut SshClient, name: &str) -> String {
        let dir = format!("/tmp/servmgrbox-live-{name}");
        client
            .exec_ok(&format!(
                "rm -rf {dir}; mkdir -p {dir}; id app >/dev/null 2>&1 || adduser -D app"
            ))
            .unwrap();
        dir
    }

    /// Выполняет команду на сервере и возвращает её вывод без хвостовых
    /// переводов строки.
    pub(crate) fn sh(client: &mut SshClient, command: &str) -> String {
        client.exec_ok(command).unwrap().trim_end().to_string()
    }

    /// Записывает файл со сверкой по контрольной сумме, как редактор.
    pub(crate) fn put(
        client: &mut SshClient,
        path: &str,
        expected: Expected,
        bytes: &[u8],
    ) -> ReplaceOutcome {
        let mut remote = SshRemote::new(client).unwrap();
        replace_file(
            &mut remote,
            Path::new(path),
            &expected,
            NewFileMode::Umask,
            Links::Follow,
            &mut |writer| {
                writer.write_all(bytes).map_err(|error| error.to_string())?;
                Ok(Verify::Sha256(sha256_hex(bytes)))
            },
        )
        .unwrap()
    }

    /// Читает файл с сервера целиком.
    pub(crate) fn get(client: &mut SshClient, path: &str) -> Vec<u8> {
        let sftp = client.sftp().unwrap();
        read_remote_bytes(&sftp, Path::new(path), 8 * 1024 * 1024, None).unwrap()
    }

    /// Записывает файл так, как это делает загрузка: по частям, со сверкой
    /// по размеру и без суммы прежнего содержимого. `cancel_after` отменяет
    /// операцию перед частью с этим номером.
    fn upload(
        client: &mut SshClient,
        path: &str,
        overwrite: bool,
        chunks: &[&[u8]],
        cancel_after: Option<usize>,
    ) -> Result<ReplaceOutcome, String> {
        let expected = if overwrite {
            Expected::Any
        } else {
            Expected::Absent
        };
        let mut remote = SshRemote::new(client).unwrap();
        replace_file(
            &mut remote,
            Path::new(path),
            &expected,
            NewFileMode::Umask,
            Links::Refuse,
            &mut |writer| {
                let mut sent = 0u64;
                for (index, chunk) in chunks.iter().enumerate() {
                    if cancel_after == Some(index) {
                        return Err("Operation cancelled".to_string());
                    }
                    writer.write_all(chunk).map_err(|error| error.to_string())?;
                    sent += chunk.len() as u64;
                }
                Ok(Verify::Size(sent))
            },
        )
    }

    /// На сервере: сохранение оставляет владельца и права и не оставляет временных файлов.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_save_keeps_owner_mode_and_leaves_nothing_behind() {
        let mut client = connect();
        let dir = workspace(&mut client, "owner");
        sh(
            &mut client,
            &format!("echo old >{dir}/conf; chown app:app {dir}/conf; chmod 640 {dir}/conf"),
        );
        let opened = sha256_hex(&get(&mut client, &format!("{dir}/conf")));
        let outcome = put(
            &mut client,
            &format!("{dir}/conf"),
            Expected::Sha256(opened),
            b"new\n",
        );
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: false });
        assert_eq!(get(&mut client, &format!("{dir}/conf")), b"new\n");
        assert_eq!(
            sh(&mut client, &format!("stat -c %U:%G:%a {dir}/conf")),
            "app:app:640"
        );
        assert_eq!(sh(&mut client, &format!("ls -A {dir}")), "conf");
    }

    /// На сервере: файл, изменённый кем-то другим, не перезаписывается.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_file_changed_on_the_server_is_not_overwritten() {
        let mut client = connect();
        let dir = workspace(&mut client, "conflict");
        sh(&mut client, &format!("echo opened >{dir}/f"));
        let opened = sha256_hex(&get(&mut client, &format!("{dir}/f")));
        sh(&mut client, &format!("echo theirs >{dir}/f"));
        let theirs = sha256_hex(b"theirs\n");

        let outcome = put(
            &mut client,
            &format!("{dir}/f"),
            Expected::Sha256(opened),
            b"mine\n",
        );
        assert_eq!(
            outcome,
            ReplaceOutcome::Changed {
                current: Some(theirs.clone())
            }
        );
        assert_eq!(get(&mut client, &format!("{dir}/f")), b"theirs\n");
        assert_eq!(sh(&mut client, &format!("ls -A {dir}")), "f");

        // «Перезаписать» отправляет сумму из предупреждения. Если файл
        // изменился ещё раз, предупреждение повторяется...
        sh(&mut client, &format!("echo theirs again >{dir}/f"));
        let outcome = put(
            &mut client,
            &format!("{dir}/f"),
            Expected::Sha256(theirs),
            b"mine\n",
        );
        let ReplaceOutcome::Changed {
            current: Some(latest),
        } = outcome
        else {
            panic!("expected a second conflict, got {outcome:?}");
        };
        // ...и запись проходит только поверх той версии, о которой
        // пользователь был предупреждён.
        let outcome = put(
            &mut client,
            &format!("{dir}/f"),
            Expected::Sha256(latest),
            b"mine\n",
        );
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: false });
        assert_eq!(get(&mut client, &format!("{dir}/f")), b"mine\n");

        sh(&mut client, &format!("rm {dir}/f"));
        let outcome = put(
            &mut client,
            &format!("{dir}/f"),
            Expected::Sha256(sha256_hex(b"mine\n")),
            b"x",
        );
        assert_eq!(outcome, ReplaceOutcome::Changed { current: None });
        assert_eq!(sh(&mut client, &format!("ls -A {dir}")), "");
    }

    /// На сервере: символические и жёсткие ссылки остаются ссылками после сохранения.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_links_stay_links() {
        let mut client = connect();
        let dir = workspace(&mut client, "links");
        sh(&mut client, &format!("mkdir {dir}/real; echo old >{dir}/real/conf; ln -s real/conf {dir}/link; echo old >{dir}/a; ln {dir}/a {dir}/b"));

        assert_eq!(
            put(
                &mut client,
                &format!("{dir}/link"),
                Expected::Any,
                b"via link\n"
            ),
            ReplaceOutcome::Written { in_place: false }
        );
        assert_eq!(
            sh(&mut client, &format!("readlink {dir}/link")),
            "real/conf"
        );
        assert_eq!(get(&mut client, &format!("{dir}/real/conf")), b"via link\n");

        assert_eq!(
            put(
                &mut client,
                &format!("{dir}/a"),
                Expected::Any,
                b"both names\n"
            ),
            ReplaceOutcome::Written { in_place: true }
        );
        assert_eq!(get(&mut client, &format!("{dir}/b")), b"both names\n");
        assert_eq!(sh(&mut client, &format!("stat -c %h {dir}/a")), "2");
        assert_eq!(
            sh(
                &mut client,
                &format!("ls -A {dir} | grep -c servmgrbox || true")
            ),
            "0"
        );
    }

    /// На сервере: загрузка поверх файла сохраняет его владельца и права.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_upload_over_a_file_keeps_its_owner_and_mode() {
        let mut client = connect();
        let dir = workspace(&mut client, "upload");
        sh(&mut client, &format!("echo old >{dir}/index.html; chown app:app {dir}/index.html; chmod 664 {dir}/index.html"));
        let outcome = upload(
            &mut client,
            &format!("{dir}/index.html"),
            true,
            &[b"<h1>", b"new</h1>\n"],
            None,
        );
        assert_eq!(outcome, Ok(ReplaceOutcome::Written { in_place: false }));
        assert_eq!(
            get(&mut client, &format!("{dir}/index.html")),
            b"<h1>new</h1>\n"
        );
        assert_eq!(
            sh(&mut client, &format!("stat -c %U:%G:%a {dir}/index.html")),
            "app:app:664"
        );

        // Без согласия на замену существующий файл не трогается.
        let outcome = upload(
            &mut client,
            &format!("{dir}/index.html"),
            false,
            &[b"x"],
            None,
        );
        assert_eq!(outcome, Ok(ReplaceOutcome::Exists));
        assert_eq!(
            get(&mut client, &format!("{dir}/index.html")),
            b"<h1>new</h1>\n"
        );
        assert_eq!(sh(&mut client, &format!("ls -A {dir}")), "index.html");
    }

    /// На сервере: отменённая загрузка папки не портит прежние файлы и не оставляет каталогов загрузки.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_cancelled_folder_upload_leaves_existing_files_and_no_staging() {
        let mut client = connect();
        let dir = workspace(&mut client, "cancel");
        sh(
            &mut client,
            &format!("echo one >{dir}/a.txt; echo two >{dir}/b.txt; echo three >{dir}/c.txt"),
        );
        // Три файла заменяются по очереди, как при загрузке папки;
        // пользователь отменяет посреди второго.
        assert!(upload(
            &mut client,
            &format!("{dir}/a.txt"),
            true,
            &[b"ONE\n"],
            None
        )
        .is_ok());
        let cancelled = upload(
            &mut client,
            &format!("{dir}/b.txt"),
            true,
            &[b"TW", b"O\n"],
            Some(1),
        );
        assert_eq!(cancelled, Err("Operation cancelled".to_string()));
        assert_eq!(get(&mut client, &format!("{dir}/a.txt")), b"ONE\n");
        assert_eq!(get(&mut client, &format!("{dir}/b.txt")), b"two\n");
        assert_eq!(get(&mut client, &format!("{dir}/c.txt")), b"three\n");
        assert_eq!(
            sh(&mut client, &format!("ls -A {dir} | tr '\\n' ' '")),
            "a.txt b.txt c.txt"
        );
    }

    /// Подключается к первому тестовому серверу под пользователем, чья
    /// оболочка входа — `tcsh`, с umask `077` в его `.cshrc`.
    pub(crate) fn connect_as_csh_user() -> SshClient {
        let mut root = connect();
        root.exec_ok(
            "echo 'umask 077' >/home/cshuser/.cshrc && chown cshuser /home/cshuser/.cshrc",
        )
        .expect(
            "the test servers need the cshuser account: ./scripts/alpine-ssh-test-servers.sh up",
        );
        SshClient::connect_for_tests("127.0.0.1:2221", "cshuser", "servmgrbox123")
            .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up")
    }

    /// На сервере: загруженный новый файл получает права по umask пользователя.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_new_file_follows_the_umask_of_the_server() {
        // У root на тестовом сервере umask 022.
        let mut client = connect();
        let dir = workspace(&mut client, "umask");
        assert_eq!(client.umask().unwrap(), 0o022);
        put(
            &mut client,
            &format!("{dir}/open"),
            Expected::Absent,
            b"x\n",
        );
        assert_eq!(sh(&mut client, &format!("stat -c %a {dir}/open")), "644");

        // Файл, прежние права которого неизвестны, закрыт для остальных.
        let mut remote = SshRemote::new(&mut client).unwrap();
        let outcome = replace_file(
            &mut remote,
            Path::new(&format!("{dir}/again")),
            &Expected::Absent,
            NewFileMode::Private,
            Links::Follow,
            &mut |writer| {
                writer
                    .write_all(b"x\n")
                    .map_err(|error| error.to_string())?;
                Ok(Verify::Size(2))
            },
        )
        .unwrap();
        drop(remote);
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: false });
        assert_eq!(sh(&mut client, &format!("stat -c %a {dir}/again")), "600");
        assert_eq!(
            sh(&mut client, &format!("ls -A {dir} | sort | tr '\\n' ' '")),
            "again open"
        );

        // У пользователя с umask 077 новый файл никому больше не виден.
        let mut strict = connect_as_csh_user();
        assert_eq!(strict.umask().unwrap(), 0o077);
        sh(&mut strict, "rm -f ~/umask-probe");
        put(
            &mut strict,
            "/home/cshuser/umask-probe",
            Expected::Absent,
            b"secret\n",
        );
        assert_eq!(
            sh(&mut client, "stat -c %U:%a /home/cshuser/umask-probe"),
            "cshuser:600"
        );
    }

    /// На сервере: новый файл в каталоге с битом setgid получает группу каталога.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_new_file_in_a_setgid_directory_gets_the_group_of_the_directory() {
        let mut client = connect();
        let dir = workspace(&mut client, "setgid");
        sh(&mut client, &format!("chgrp app {dir}; chmod 2775 {dir}"));
        let outcome = put(
            &mut client,
            &format!("{dir}/page"),
            Expected::Absent,
            b"x\n",
        );
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: false });
        assert_eq!(
            sh(&mut client, &format!("stat -c %U:%G:%a {dir}/page")),
            "root:app:644"
        );
        assert_eq!(sh(&mut client, &format!("ls -A {dir}")), "page");
    }

    /// На сервере: загрузка поверх символической ссылки отклоняется, ссылка и её цель не меняются.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_an_upload_over_a_symbolic_link_is_refused() {
        let mut client = connect();
        let dir = workspace(&mut client, "uplink");
        sh(
            &mut client,
            &format!(
                "echo target >{dir}/real; ln -s real {dir}/link; ln -s /nowhere {dir}/dangling"
            ),
        );
        // С согласием на замену: ни ссылка, ни её цель не меняются.
        let outcome = upload(
            &mut client,
            &format!("{dir}/link"),
            true,
            &[b"mine\n"],
            None,
        )
        .unwrap();
        assert!(
            matches!(&outcome, ReplaceOutcome::Refused { message, .. } if message.contains("symbolic link")),
            "{outcome:?}"
        );
        assert_eq!(sh(&mut client, &format!("readlink {dir}/link")), "real");
        assert_eq!(get(&mut client, &format!("{dir}/real")), b"target\n");
        // Без согласия ссылка считается занятым именем, даже висячая.
        for name in ["link", "dangling"] {
            let outcome = upload(
                &mut client,
                &format!("{dir}/{name}"),
                false,
                &[b"mine\n"],
                None,
            );
            assert_eq!(outcome.unwrap(), ReplaceOutcome::Exists, "{name}");
        }
        assert_eq!(
            sh(&mut client, &format!("ls -A {dir} | sort | tr '\\n' ' '")),
            "dangling link real"
        );
    }

    /// На сервере: `is_link` отличает ссылку от обычного файла.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_symbolic_link_is_told_apart_from_a_file() {
        // Загрузка отказывается писать поверх ссылки и узнаёт её этим вызовом.
        let mut client = connect();
        let dir = workspace(&mut client, "islink");
        sh(
            &mut client,
            &format!("echo x >{dir}/file; ln -s file {dir}/link; ln -s /nowhere {dir}/dangling"),
        );
        let mut remote = SshRemote::new(&mut client).unwrap();
        let mut is_link = |name: &str| remote.is_link(Path::new(&format!("{dir}/{name}"))).unwrap();
        assert!(is_link("link"));
        assert!(is_link("dangling"));
        assert!(!is_link("file"));
        assert!(!is_link("missing"));
    }

    /// На сервере: сохранение работает у пользователя с оболочкой входа tcsh.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_saving_works_for_a_user_whose_login_shell_is_tcsh() {
        let mut root = connect();
        let mut client = connect_as_csh_user();
        assert!(sh(&mut client, "echo $shell").ends_with("tcsh"));
        sh(&mut client, "rm -rf ~/csh-save; mkdir ~/csh-save");
        sh(
            &mut client,
            "echo old > ~/csh-save/conf; chmod 640 ~/csh-save/conf",
        );
        let path = "/home/cshuser/csh-save/conf";
        let opened = sha256_hex(&get(&mut client, path));

        let outcome = put(&mut client, path, Expected::Sha256(opened), b"new\n");
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: false });
        assert_eq!(get(&mut client, path), b"new\n");
        assert_eq!(
            sh(&mut root, &format!("stat -c %U:%a {path}")),
            "cshuser:640"
        );
        assert_eq!(sh(&mut root, "ls -A /home/cshuser/csh-save"), "conf");
    }

    /// На сервере: создание не заменяет существующий файл, а каталог загрузки закрыт от других.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_creating_never_replaces_and_staging_is_private() {
        let mut client = connect();
        let dir = workspace(&mut client, "create");
        assert_eq!(
            put(
                &mut client,
                &format!("{dir}/new"),
                Expected::Absent,
                b"first\n"
            ),
            ReplaceOutcome::Written { in_place: false }
        );
        assert_eq!(sh(&mut client, &format!("stat -c %a {dir}/new")), "644");
        assert_eq!(
            put(
                &mut client,
                &format!("{dir}/new"),
                Expected::Absent,
                b"second\n"
            ),
            ReplaceOutcome::Exists
        );
        assert_eq!(get(&mut client, &format!("{dir}/new")), b"first\n");

        // Пока идёт загрузка, временный файл доступен только владельцу.
        let mut remote = SshRemote::new(&mut client).unwrap();
        let staging = PathBuf::from(format!("{dir}/.probe.servmgrbox-test.tmp"));
        drop(remote.create_private(&staging).unwrap());
        assert!(
            remote.create_private(&staging).is_err(),
            "must not reuse a staging file"
        );
        drop(remote);
        assert_eq!(
            sh(
                &mut client,
                &format!("stat -c %a {dir}/.probe.servmgrbox-test.tmp")
            ),
            "600"
        );
    }
}
