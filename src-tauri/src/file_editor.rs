//! Редактор файлов: открытие текстового файла с сервера и сохранение правок.
//!
//! Редактор открывает только те файлы, которые может сохранить без потерь, и
//! запоминает версию, которую прочитал. При сохранении файл на сервере
//! сверяется с этой версией: чужие правки не затираются молча.
//!
//! Сама запись идёт через `remote_write`.

use crate::file_failure::{FileFailure, FileReason};
use crate::remote_write::WriteRefusal;
use crate::remote_write::{
    read_remote_bytes, replace_file, sha256_hex, Expected, Links, NewFileMode, ReplaceOutcome,
    SshRemote, Verify,
};
use crate::server_path::ServerPath;
use crate::ssh::{ensure_not_cancelled, with_client};
use crate::storage::Store;
use crate::AppError;
use serde::{Deserialize, Serialize};

/// Как заканчиваются строки в файле, открытом в редакторе. Сам редактор
/// всегда видит LF; это значение говорит, что записать обратно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    Lf,
    Crlf,
}

/// Файл с сервера, открытый для правки. `sha256` обозначает прочитанную
/// версию и возвращается при сохранении.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFileContent {
    pub content: String,
    pub sha256: String,
    pub line_ending: LineEnding,
}

/// Что произошло с файлом, который приложение пыталось записать. Передаётся
/// данными, а не строкой ошибки, чтобы текст с сервера не мог это изобразить.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RemoteWriteResult {
    Saved {
        sha256: String,
        in_place: bool,
    },
    /// Файл изменился на сервере; `current` — его нынешняя сумма или `None`,
    /// если файл удалён. Ничего не записано.
    Changed {
        current: Option<String>,
    },
    /// Ничего не записано. `message` — объяснение скрипта записи как есть.
    Refused {
        reason: WriteRefusal,
        message: String,
    },
    Restored {
        backup: String,
    },
    Damaged {
        backup: String,
    },
    Unknown {
        message: String,
    },
}

/// Предел размера файла для редактора: он целиком держится в памяти и в окне.
const EDITOR_LIMIT_BYTES: usize = 5 * 1024 * 1024;
/// Предел при подсчёте суммы файла, который вернулся после удаления.
const REAPPEARED_LIMIT_BYTES: usize = 64 * 1024 * 1024;

/// Делит файл на текст для редактора и вид концов строк, который нужно
/// вернуть при сохранении. Отклоняет всё, что редактор не смог бы записать
/// обратно байт в байт: двоичные файлы, текст не в UTF-8, смешанные концы
/// строк.
fn decode_text(bytes: &[u8]) -> Result<(String, LineEnding), FileReason> {
    if bytes.contains(&0) {
        return Err(FileReason::Binary);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| FileReason::NotUtf8)?;
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let cr = text.matches('\r').count() - crlf;
    // Поле ввода в окне приводит концы строк к одному виду, поэтому смешанные
    // концы и одиночные CR сохранить нельзя.
    if cr > 0 || (crlf > 0 && lf > 0) {
        return Err(FileReason::MixedLineEndings);
    }
    if crlf > 0 {
        Ok((text.replace("\r\n", "\n"), LineEnding::Crlf))
    } else {
        Ok((text.to_string(), LineEnding::Lf))
    }
}

/// Обратное к `decode_text`: текст из редактора превращается в байты файла.
/// Редактор отдаёт только LF, даже если текст набран в Windows.
fn encode_text(content: &str, line_ending: LineEnding) -> Vec<u8> {
    let unix = content.replace("\r\n", "\n");
    match line_ending {
        LineEnding::Lf => unix.into_bytes(),
        LineEnding::Crlf => unix.replace('\n', "\r\n").into_bytes(),
    }
}

/// Похожа ли строка на сумму SHA-256. Ничего другого в качестве ожидаемой
/// версии файла не принимается.
fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Отказ в чтении файла для редактора. Отмена остаётся отменой: её ждёт
/// очередь операций.
fn editor_read_failure(error: AppError, path: &ServerPath) -> AppError {
    match FileFailure::from_error(error, path) {
        failure if failure.reason == FileReason::Cancelled => AppError::CANCELLED,
        failure => failure.into(),
    }
}

/// Открывает файл для редактора: текст, контрольная сумма прочитанных байтов
/// и вид концов строк. Файл, который нельзя сохранить без потерь, не
/// открывается, и ошибка объясняет почему.
pub fn read_file(
    store: &Store,
    server_id: &str,
    path: &str,
    operation_id: Option<&str>,
) -> Result<RemoteFileContent, AppError> {
    let path = ServerPath::parse(path)?;
    with_client(store, server_id, operation_id, |client, _| {
        client.check_cancelled()?;
        let cancellation = client.cancellation_token();
        let sftp = client.sftp()?;
        // Размер узнаётся до чтения: причину «слишком велик» называет число,
        // а не текст ошибки.
        let stat = sftp
            .stat(&path)
            .map_err(|error| AppError::from(FileFailure::from_sftp(&error, &path)))?;
        if stat
            .size
            .is_some_and(|size| size > EDITOR_LIMIT_BYTES as u64)
        {
            return Err(FileFailure::new(FileReason::TooLarge, &path).into());
        }
        // Пробное открытие: только ответ на него несёт код причины «нет прав»,
        // общая функция чтения возвращает ошибку уже текстом.
        sftp.open(&path)
            .map_err(|error| AppError::from(FileFailure::from_sftp(&error, &path)))?;
        let bytes = read_remote_bytes(&sftp, &path, EDITOR_LIMIT_BYTES, cancellation.as_ref())
            .map_err(|error| editor_read_failure(error, &path))?;
        let (content, line_ending) =
            decode_text(&bytes).map_err(|reason| FileFailure::new(reason, &path))?;
        Ok(RemoteFileContent {
            content,
            sha256: sha256_hex(&bytes),
            line_ending,
        })
    })
}

/// Сохраняет текст из редактора поверх файла на сервере.
///
/// `expected_sha256` — сумма, которую редактор получил при открытии; `None`
/// означает, что файла быть не должно. Файл, который больше не совпадает с
/// ожидаемым, не трогается, и возвращается `Changed`.
///
/// Исход возвращается значением, а не ошибкой: текст сервера не может выдать
/// себя за конфликт или успех.
pub fn write_file(
    store: &Store,
    server_id: &str,
    path: &str,
    content: &str,
    line_ending: LineEnding,
    expected_sha256: Option<&str>,
    operation_id: Option<&str>,
) -> Result<RemoteWriteResult, AppError> {
    let bytes = encode_text(content, line_ending);
    if bytes.len() > EDITOR_LIMIT_BYTES {
        return Err(FileFailure::new(FileReason::TooLarge, &ServerPath::new(path)).into());
    }
    let expected = match expected_sha256 {
        Some(sum) if is_sha256(sum) => Expected::Sha256(sum.to_ascii_lowercase()),
        Some(_) => return Err("Reopen the file before saving it".into()),
        None => Expected::Absent,
    };
    let sum = sha256_hex(&bytes);
    let path = ServerPath::parse(path)?;
    with_client(store, server_id, operation_id, |client, _| {
        let cancellation = client.cancellation_token();
        let mut remote = SshRemote::new(client)?;
        let outcome = replace_file(
            &mut remote,
            &path,
            &expected,
            NewFileMode::Private,
            Links::Follow,
            &mut |writer| {
                for chunk in bytes.chunks(128 * 1024) {
                    ensure_not_cancelled(cancellation.as_ref())?;
                    writer
                        .write_all(chunk)
                        .map_err(|error| format!("Could not upload {}: {error}", path))?;
                }
                Ok(Verify::Sha256(sum.clone()))
            },
        )?;
        Ok(match outcome {
            ReplaceOutcome::Written { in_place } => RemoteWriteResult::Saved {
                sha256: sum.clone(),
                in_place,
            },
            ReplaceOutcome::Changed { current } => RemoteWriteResult::Changed { current },
            ReplaceOutcome::Exists => {
                // Когда редактор смотрел в прошлый раз, файл был удалён, а
                // теперь появился снова. Сообщаем, что в нём сейчас.
                let current = read_remote_bytes(
                    remote.sftp(),
                    &path,
                    REAPPEARED_LIMIT_BYTES,
                    cancellation.as_ref(),
                )?;
                RemoteWriteResult::Changed {
                    current: Some(sha256_hex(&current)),
                }
            }
            ReplaceOutcome::Refused { reason, message } => {
                RemoteWriteResult::Refused { reason, message }
            }
            ReplaceOutcome::Restored { backup } => RemoteWriteResult::Restored { backup },
            ReplaceOutcome::Damaged { backup } => RemoteWriteResult::Damaged { backup },
            ReplaceOutcome::Unknown { message } => RemoteWriteResult::Unknown { message },
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Файлы, которые редактор обязан вернуть неизменными, если ничего не
    /// правилось.
    const ROUND_TRIP: [&[u8]; 8] = [
        b"plain\ntext\n",
        b"no trailing newline",
        b"\nstarts with an empty line\n",
        b"\n\n",
        b"windows\r\nfile\r\n",
        b"windows\r\nno trailing newline",
        b"\xEF\xBB\xBFwith a BOM\r\n",
        "кириллица и emoji 🙂\n".as_bytes(),
    ];

    /// Открытие и сохранение без правок не меняет ни одного байта.
    #[test]
    fn opening_and_saving_without_edits_keeps_every_byte() {
        for original in ROUND_TRIP {
            let (text, ending) = decode_text(original).unwrap();
            assert!(!text.contains('\r'), "{original:?}");
            assert_eq!(encode_text(&text, ending), original, "{original:?}");
        }
        assert_eq!(encode_text("", LineEnding::Lf), b"");
    }

    /// Вид окончаний строк определяется по содержимому.
    #[test]
    fn line_endings_are_detected() {
        assert_eq!(decode_text(b"a\nb\n").unwrap().1, LineEnding::Lf);
        assert_eq!(
            decode_text(b"a\r\nb\r\n").unwrap(),
            ("a\nb\n".to_string(), LineEnding::Crlf)
        );
        assert_eq!(decode_text(b"one line").unwrap().1, LineEnding::Lf);
    }

    /// Правка в файле с CRLF оставляет CRLF во всех строках.
    #[test]
    fn an_edit_in_a_crlf_file_keeps_crlf_everywhere() {
        let (text, ending) = decode_text(b"listen 80;\r\nroot /var/www;\r\n").unwrap();
        // Поле ввода в окне отдаёт только LF, даже для текста из Windows.
        let edited = text.replace("80", "8080") + "index index.html;\n";
        assert_eq!(
            encode_text(&edited, ending),
            b"listen 8080;\r\nroot /var/www;\r\nindex index.html;\r\n"
        );
        assert_eq!(encode_text("a\r\nb\n", LineEnding::Crlf), b"a\r\nb\r\n");
    }

    /// Файл, который нельзя сохранить без потерь, не открывается для правки.
    #[test]
    fn files_that_cannot_be_saved_losslessly_are_refused() {
        // «привет» в CP1251: это не UTF-8.
        assert_eq!(
            decode_text(b"\xEF\xF0\xE8\xE2\xE5\xF2\n"),
            Err(FileReason::NotUtf8)
        );
        assert_eq!(decode_text(b"latin \xE9\n"), Err(FileReason::NotUtf8));
        for mixed in [
            &b"a\r\nb\n"[..],
            b"a\nb\r\n",
            b"old mac\rfile\r",
            b"a\r\nb\rc\r\n",
        ] {
            assert!(
                decode_text(mixed) == Err(FileReason::MixedLineEndings),
                "{mixed:?}"
            );
        }
        assert_eq!(decode_text(b"bin\0ary"), Err(FileReason::Binary));
    }

    /// Ожидаемой версией файла принимается только sha256.
    #[test]
    fn only_a_sha256_is_accepted_as_the_expected_version() {
        assert!(is_sha256(&sha256_hex(b"x")));
        assert!(!is_sha256("any"));
        assert!(!is_sha256(&"g".repeat(64)));
    }
}

/// Сквозные тесты на настоящем sshd; как их запускать, описано в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::app_error::Refusal;
    use crate::remote_write::live_tests::{connect, get, put, workspace};

    /// На сервере: редактор сохраняет CRLF и пустую первую строку.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_editor_round_trip_keeps_crlf_and_the_empty_first_line() {
        let mut client = connect();
        let dir = workspace(&mut client, "crlf");
        let original: &[u8] = b"\r\n# managed\r\nlisten 80;\r\nno newline at the end";
        assert_eq!(
            put(
                &mut client,
                &format!("{dir}/site.conf"),
                Expected::Absent,
                original
            ),
            ReplaceOutcome::Written { in_place: false }
        );
        // Открываем, как редактор, меняем одно слово и сохраняем, как редактор.
        let read = get(&mut client, &format!("{dir}/site.conf"));
        let (text, ending) = decode_text(&read).unwrap();
        assert!(text.starts_with("\n# managed\n"));
        let saved = encode_text(&text.replace("80", "8080"), ending);
        let outcome = put(
            &mut client,
            &format!("{dir}/site.conf"),
            Expected::Sha256(sha256_hex(&read)),
            &saved,
        );
        assert_eq!(outcome, ReplaceOutcome::Written { in_place: false });
        assert_eq!(
            get(&mut client, &format!("{dir}/site.conf")),
            b"\r\n# managed\r\nlisten 8080;\r\nno newline at the end"
        );
        // А без правок байты совпадают полностью.
        let untouched = encode_text(&decode_text(original).unwrap().0, ending);
        assert_eq!(untouched, original);
    }

    /// На сервере: файл, который редактор не откроет, отклонён с причиной, а
    /// не с текстом.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_file_the_editor_cannot_open_is_refused_with_a_reason() {
        use crate::remote_write::live_tests::sh;
        use crate::ssh::live_tests::Live;
        let mut client = connect();
        let dir = workspace(&mut client, "editor-reasons");
        sh(
            &mut client,
            &format!(
                "cd '{dir}' && printf 'a\\0b' > binary && printf '\\351\\n' > latin && printf 'a\\r\\nb\\n' > mixed \
                 && dd if=/dev/zero of=big bs=1024 count=5200 2>/dev/null && echo x > secret && chmod 600 secret \
                 && echo ok > fine && chmod 755 '{dir}'"
            ),
        );
        let live = Live::new();
        let id = live.trusted_server(2221).id;
        let user = live.trusted_server_as(2221, "cshuser").id;
        let reason = |server: &str, name: &str| {
            let error = read_file(&live.store, server, &format!("{dir}/{name}"), None).unwrap_err();
            FileFailure::of(&error)
                .unwrap_or_else(|| panic!("no reason in {error}"))
                .reason
        };
        assert_eq!(reason(&id, "binary"), FileReason::Binary);
        assert_eq!(reason(&id, "latin"), FileReason::NotUtf8);
        assert_eq!(reason(&id, "mixed"), FileReason::MixedLineEndings);
        assert_eq!(reason(&id, "big"), FileReason::TooLarge);
        assert_eq!(reason(&id, "gone"), FileReason::NotFound);
        assert_eq!(reason(&user, "secret"), FileReason::PermissionDenied);
        let fine = read_file(&live.store, &id, &format!("{dir}/fine"), None).unwrap();
        assert_eq!(fine.content, "ok\n");
    }
}
