//! Редактор файлов: открытие текстового файла с сервера и сохранение правок.
//!
//! Редактор открывает только те файлы, которые может сохранить без потерь, и
//! запоминает версию, которую прочитал. При сохранении файл на сервере
//! сверяется с этой версией: чужие правки не затираются молча.
//!
//! Сама запись идёт через `remote_write`.

use crate::models::{LineEnding, RemoteFileContent, RemoteWriteResult};
use crate::remote_write::{
    read_remote_bytes, remote_path, replace_file, sha256_hex, Expected, Links, NewFileMode,
    ReplaceOutcome, SshRemote, Verify,
};
use crate::ssh::{ensure_not_cancelled, with_client};
use crate::storage::Store;

/// Предел размера файла для редактора: он целиком держится в памяти и в окне.
const EDITOR_LIMIT_BYTES: usize = 5 * 1024 * 1024;
/// Предел при подсчёте суммы файла, который вернулся после удаления.
const REAPPEARED_LIMIT_BYTES: usize = 64 * 1024 * 1024;

/// Делит файл на текст для редактора и вид концов строк, который нужно
/// вернуть при сохранении. Отклоняет всё, что редактор не смог бы записать
/// обратно байт в байт: двоичные файлы, текст не в UTF-8, смешанные концы
/// строк.
fn decode_text(bytes: &[u8]) -> Result<(String, LineEnding), String> {
    if bytes.contains(&0) {
        return Err("That file looks binary and cannot be opened in the editor".to_string());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        "This file is not UTF-8 text. Saving it from the editor would damage it, so it was not opened.".to_string()
    })?;
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let cr = text.matches('\r').count() - crlf;
    // Поле ввода в окне приводит концы строк к одному виду, поэтому смешанные
    // концы и одиночные CR сохранить нельзя.
    if cr > 0 || (crlf > 0 && lf > 0) {
        return Err("This file mixes line endings (CRLF, LF or CR). Saving it from the editor would change them, so it was not opened.".to_string());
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

/// Открывает файл для редактора: текст, контрольная сумма прочитанных байтов
/// и вид концов строк. Файл, который нельзя сохранить без потерь, не
/// открывается, и ошибка объясняет почему.
pub fn read_file(
    store: &Store,
    server_id: &str,
    path: &str,
    operation_id: Option<&str>,
) -> Result<RemoteFileContent, String> {
    let path = remote_path(path)?;
    with_client(store, server_id, operation_id, |client, _| {
        client.check_cancelled()?;
        let cancellation = client.cancellation_token();
        let sftp = client.sftp()?;
        let bytes = read_remote_bytes(&sftp, &path, EDITOR_LIMIT_BYTES, cancellation.as_ref())
            .map_err(|error| {
                if error.contains("is larger than") {
                    "This editor is limited to files smaller than 5 MB".to_string()
                } else {
                    error
                }
            })?;
        let (content, line_ending) = decode_text(&bytes)?;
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
) -> Result<RemoteWriteResult, String> {
    let bytes = encode_text(content, line_ending);
    if bytes.len() > EDITOR_LIMIT_BYTES {
        return Err("This editor is limited to files smaller than 5 MB".to_string());
    }
    let expected = match expected_sha256 {
        Some(sum) if is_sha256(sum) => Expected::Sha256(sum.to_ascii_lowercase()),
        Some(_) => return Err("Reopen the file before saving it".to_string()),
        None => Expected::Absent,
    };
    let sum = sha256_hex(&bytes);
    let path = remote_path(path)?;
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
                        .map_err(|error| format!("Could not upload {}: {error}", path.display()))?;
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
            ReplaceOutcome::Refused { message } => RemoteWriteResult::Refused { message },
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
        assert!(decode_text(b"\xEF\xF0\xE8\xE2\xE5\xF2\n")
            .unwrap_err()
            .contains("UTF-8"));
        assert!(decode_text(b"latin \xE9\n").unwrap_err().contains("UTF-8"));
        for mixed in [
            &b"a\r\nb\n"[..],
            b"a\nb\r\n",
            b"old mac\rfile\r",
            b"a\r\nb\rc\r\n",
        ] {
            assert!(
                decode_text(mixed).unwrap_err().contains("line endings"),
                "{mixed:?}"
            );
        }
        assert!(decode_text(b"bin\0ary").unwrap_err().contains("binary"));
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
}
