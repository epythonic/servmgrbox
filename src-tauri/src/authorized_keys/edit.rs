//! Правка `authorized_keys`: новое содержимое считается в памяти по байтам
//! файла, а сам файл подменяется целиком через `remote_write`.
//!
//! Что останется после удаления, решает файл, только что прочитанный с сервера,
//! а не список на экране.

use super::line::{find_key, key_lines, line_id, KeyLine, NotAKey};
use super::own_key::ConnectionKey;
use super::{key_file, read_key_file, Rules};
use crate::authorized_keys::{
    KeyAddResult, KeyRemoveResult, KeyRisk, KeyVerdict, OwnKey, SshdSettings,
};
use crate::key_failure::{KeyFailure, KeyReason};
use crate::remote_write::WriteRefusal;
use crate::remote_write::{
    replace_file, sha256_hex, write_failure, Expected, Links, NewFileMode, Remote as _,
    ReplaceOutcome, SshRemote, Verify,
};
use crate::ssh::Limits;
use crate::ssh::SshClient;
use crate::AppError;

/// Предел длины строки добавляемого ключа.
const KEY_LINE_LIMIT: usize = 20_000;
/// Скрипт, который после отказа выясняет, есть ли место и право записи.
const PROBE_SCRIPT: &str = include_str!("../scripts/key_write_probe.sh");
/// Предел его вывода: он печатает одно слово.
const PROBE_LIMIT: usize = 4 * 1024;

/// Ключ с такими данными уже есть в строке `id`; записывать нечего.
#[derive(Debug, PartialEq, Eq)]
struct AlreadyPresent {
    id: String,
}

/// Почему удаление ничего не пишет.
#[derive(Debug, PartialEq, Eq)]
enum NotRemoved {
    /// Такого ключа в файле нет.
    NotFound,
    /// Удаление может закрыть доступ, а пользователь на это не соглашался.
    NeedsConsent {
        own: OwnKey,
        /// Не останется ключа, который пустит отсюда наверняка.
        last: bool,
        /// При этом останутся ключи, о которых наверняка сказать нельзя.
        doubtful: bool,
    },
}

/// Закрытый ли это ключ: заголовок OpenSSH, PEM или PuTTY либо начало данных
/// закрытого ключа OpenSSH. Сами слова «private key» бывают и в комментарии
/// открытого ключа.
fn is_private(text: &str) -> bool {
    let titled = |edge: &str| {
        text.split(edge).skip(1).any(|rest| {
            rest.split("--")
                .next()
                .unwrap_or(rest)
                .contains("PRIVATE KEY")
        })
    };
    titled("BEGIN ")
        || titled("END ")
        || text.contains("PuTTY-User-Key-File-")
        || text.contains("b3BlbnNzaC1rZXktdjE")
}

/// Проверяет текст, который пользователь хочет добавить, и находит в нём ключ.
/// Возвращает строку для файла вместе с разобранным ключом. Закрытый ключ
/// узнаётся первым, и ни один отказ введённого текста не повторяет.
pub(super) fn validate_key(text: &str) -> Result<(String, KeyLine), KeyFailure> {
    let refuse = |reason| Err(KeyFailure::new(reason));
    let text = text.trim_start_matches('\u{feff}').trim();
    if is_private(text) {
        return refuse(KeyReason::PrivateKey);
    }
    if text.len() > KEY_LINE_LIMIT {
        return refuse(KeyReason::TooLong);
    }
    if text.contains(['\n', '\r']) {
        return refuse(KeyReason::SeveralLines);
    }
    if text.contains('\0') {
        return refuse(KeyReason::NotAKey);
    }
    let key = match find_key(text.as_bytes()) {
        Ok(key) => key,
        Err(NotAKey::Truncated) => return refuse(KeyReason::Truncated),
        Err(NotAKey::Certificate) => return refuse(KeyReason::Certificate),
        Err(NotAKey::Other) => return refuse(KeyReason::NotAKey),
    };
    let options = super::options::parse_options(key.options.as_bytes());
    if key.split_options || options.broken || options.bad_expiry {
        return refuse(KeyReason::BadOptions);
    }
    Ok((text.to_string(), key))
}

/// Добавляет ключ отдельной строкой в конец файла. Повтор узнаётся по данным
/// ключа, а не по строке: комментарий и параметры бывают разными.
fn add_key(file: &[u8], line: &str, blob: &[u8]) -> Result<Vec<u8>, AlreadyPresent> {
    let present = key_lines(file).find(|line| find_key(line).is_ok_and(|key| key.blob == blob));
    if let Some(line) = present {
        return Err(AlreadyPresent { id: line_id(line) });
    }
    let mut updated = file.to_vec();
    // Последняя строка без перевода строки иначе склеилась бы с новым ключом,
    // и оба перестали бы работать.
    if !updated.is_empty() && !updated.ends_with(b"\n") {
        updated.push(b'\n');
    }
    updated.extend_from_slice(line.as_bytes());
    updated.push(b'\n');
    Ok(updated)
}

/// Удаляет ключ с этим идентификатором, во всех одинаковых строках сразу.
///
/// Отказывается, пока пользователь не согласился с тем, что после удаления не
/// останется ключа, который пустит отсюда наверняка (`Last`), или что приложение
/// само вошло этим ключом (`Own`). Ключ, который останется в другой надёжной
/// строке, доступа не лишает.
fn remove_key(
    file: &[u8],
    id: &str,
    accepted: &[KeyRisk],
    rules: &Rules<'_>,
    own: &ConnectionKey,
) -> Result<Vec<u8>, NotRemoved> {
    let mut updated = Vec::with_capacity(file.len());
    let mut removed = None;
    let mut left = Vec::new();
    let mut doubtful = false;
    for line in key_lines(file) {
        let key = find_key(line).ok();
        if key.is_some() && line_id(line) == id {
            removed = key;
            continue;
        }
        if let Some(key) = key {
            let judged = rules.judge(&key);
            if judged.sure {
                left.push(key);
            } else {
                doubtful |= matches!(judged.verdict, KeyVerdict::Works | KeyVerdict::Unknown);
            }
        }
        updated.extend_from_slice(line);
    }
    let Some(removed) = removed else {
        return Err(NotRemoved::NotFound);
    };
    let last = left.is_empty();
    let own = if left.iter().any(|key| key.blob == removed.blob) {
        OwnKey::No
    } else {
        own.is(&removed.blob)
    };
    let agreed = (!last || accepted.contains(&KeyRisk::Last))
        && (own == OwnKey::No || accepted.contains(&KeyRisk::Own));
    if agreed {
        Ok(updated)
    } else {
        Err(NotRemoved::NeedsConsent {
            own,
            last,
            doubtful: last && doubtful,
        })
    }
}

/// Называет причину, по которой файл не записан и остался прежним. Сервер
/// отвечает на разные беды одинаково, поэтому место и права проверяет
/// отдельный запрос. Если не ответил и он, пропала связь: остаются слова, с
/// которыми запись не удалась.
fn explain(client: &mut SshClient, path: &str, size: usize, detail: String) -> AppError {
    let size = size.to_string();
    let Ok(answer) =
        client.read_script(PROBE_SCRIPT, &[path, &size], Limits::of_output(PROBE_LIMIT))
    else {
        return detail.into();
    };
    let reason = match answer.trim() {
        "full" => KeyReason::NoSpace,
        "closed" => KeyReason::ReadOnly,
        _ => KeyReason::NotWritten,
    };
    KeyFailure::at(reason, path, &detail).into()
}

/// Подменяет файл ключей. `existing` — содержимое, из которого получено новое:
/// если файл с тех пор изменился, ничего не пишется и ответ — `false`.
///
/// Если файла ещё нет, создаёт `~/.ssh` с правами `700` и файл с правами `600`:
/// иначе sshd откажется принимать ключи.
fn write_keys(
    client: &mut SshClient,
    existing: Option<&[u8]>,
    updated: &[u8],
) -> Result<bool, AppError> {
    let mut remote = SshRemote::new(client)?;
    let (ssh_directory, path) = key_file(&mut remote)?;
    let shown = path.text().into_owned();
    let sum = sha256_hex(updated);
    let mut write = || {
        let expected = match existing {
            Some(bytes) => Expected::Sha256(sha256_hex(bytes)),
            None => {
                if !remote.exists(&ssh_directory)? {
                    remote
                        .sftp()
                        .mkdir(&ssh_directory, 0o700)
                        .map_err(|error| format!("Could not create ~/.ssh: {error}"))?;
                    // На права mkdir влияет umask сервера, а sshd требует 700.
                    remote.set_mode(&ssh_directory, 0o700)?;
                }
                Expected::Absent
            }
        };
        replace_file(
            &mut remote,
            &path,
            &expected,
            NewFileMode::Private,
            Links::Follow,
            &mut |writer| {
                writer
                    .write_all(updated)
                    .map_err(|error| format!("Could not upload the key file: {error}"))?;
                Ok(Verify::Sha256(sum.clone()))
            },
        )
    };
    let outcome = write();
    drop(remote);
    let failed =
        |reason, target: &str, detail: &str| Err(KeyFailure::at(reason, target, detail).into());
    match outcome {
        Ok(ReplaceOutcome::Written { .. }) => Ok(true),
        // Кто-то другой изменил файл между чтением и подменой.
        Ok(ReplaceOutcome::Changed { .. } | ReplaceOutcome::Exists) => Ok(false),
        Ok(ReplaceOutcome::Restored { backup }) => failed(KeyReason::Restored, &backup, ""),
        Ok(ReplaceOutcome::Damaged { backup }) => failed(KeyReason::Damaged, &backup, ""),
        Ok(ReplaceOutcome::Unknown { message }) => failed(KeyReason::Unknown, &shown, &message),
        Ok(ReplaceOutcome::Refused {
            reason: WriteRefusal::MissingProgram,
            message,
        }) => failed(KeyReason::MissingTool, &shown, &message),
        Ok(ref refused @ ReplaceOutcome::Refused { ref message, .. }) => {
            let detail = if message.is_empty() {
                write_failure(&path, refused).unwrap_or_default()
            } else {
                message.clone()
            };
            Err(explain(client, &shown, updated.len(), detail))
        }
        Err(AppError::Message { message }) => Err(explain(client, &shown, updated.len(), message)),
        // Отмена и вопросы приложения остаются собой.
        Err(decided) => Err(decided),
    }
}

/// Добавляет ключ на уже открытом соединении.
pub(super) fn add(client: &mut SshClient, text: &str) -> Result<KeyAddResult, AppError> {
    let (line, key) = validate_key(text)?;
    let existing = read_key_file(client)?;
    match add_key(existing.as_deref().unwrap_or_default(), &line, &key.blob) {
        Err(AlreadyPresent { id }) => Ok(KeyAddResult::AlreadyPresent { id }),
        Ok(updated) => Ok(if write_keys(client, existing.as_deref(), &updated)? {
            KeyAddResult::Done {
                id: line_id(line.as_bytes()),
            }
        } else {
            KeyAddResult::Changed
        }),
    }
}

/// Удаляет ключ на уже открытом соединении. `accepted` — с чем пользователь
/// согласился; если опасностей больше, ничего не пишется, и ответ называет их.
pub(super) fn remove(
    client: &mut SshClient,
    id: &str,
    accepted: &[KeyRisk],
    settings: Option<&SshdSettings>,
    own: &ConnectionKey,
) -> Result<KeyRemoveResult, AppError> {
    let access = super::access::read_access(client)?;
    let rules = Rules {
        access: &access,
        settings,
    };
    let Some(existing) = read_key_file(client)? else {
        return Ok(KeyRemoveResult::NotFound);
    };
    match remove_key(&existing, id, accepted, &rules, own) {
        Err(NotRemoved::NeedsConsent {
            own,
            last,
            doubtful,
        }) => Ok(KeyRemoveResult::NeedsConsent {
            own,
            last,
            doubtful,
            password: settings.and_then(|settings| settings.password),
        }),
        Ok(updated) => Ok(if write_keys(client, Some(&existing), &updated)? {
            KeyRemoveResult::Done
        } else {
            KeyRemoveResult::Changed
        }),
        Err(NotRemoved::NotFound) => Ok(KeyRemoveResult::NotFound),
    }
}

#[cfg(test)]
mod tests {
    use super::super::line::tests::{EC, ED, NEW, RSA};
    use super::super::tests::{list_keys, usual_access};
    use super::*;

    /// Отказ удалить последний ключ, когда приложение вошло по паролю.
    const LAST: Result<Vec<u8>, NotRemoved> = Err(NotRemoved::NeedsConsent {
        own: OwnKey::No,
        last: true,
        doubtful: false,
    });

    /// Содержимое файла после правки; падает, если правка ничего не пишет.
    fn written<E: std::fmt::Debug>(edit: Result<Vec<u8>, E>) -> String {
        String::from_utf8(edit.unwrap()).unwrap()
    }

    /// Добавляет строку так же, как это делает команда.
    fn added(file: &[u8], line: &str) -> Result<Vec<u8>, AlreadyPresent> {
        let (line, key) = validate_key(line).unwrap();
        add_key(file, &line, &key.blob)
    }

    /// Удаляет ключ на обычном сервере, когда приложение вошло по паролю.
    fn removed(file: &[u8], id: &str, allow_last: bool) -> Result<Vec<u8>, NotRemoved> {
        let accepted: &[KeyRisk] = if allow_last { &[KeyRisk::Last] } else { &[] };
        removed_by(file, id, accepted, &ConnectionKey::None)
    }

    /// Удаляет ключ на обычном сервере, когда приложение вошло так.
    fn removed_by(
        file: &[u8],
        id: &str,
        accepted: &[KeyRisk],
        own: &ConnectionKey,
    ) -> Result<Vec<u8>, NotRemoved> {
        let access = usual_access();
        let rules = Rules {
            access: &access,
            settings: None,
        };
        remove_key(file, id, accepted, &rules, own)
    }

    /// Идентификатор строки с таким текстом.
    fn id(line: &str) -> String {
        line_id(line.as_bytes())
    }

    /// Новый ключ пишется с новой строки, даже если файл не кончается переводом строки.
    #[test]
    fn a_new_key_gets_its_own_line_when_the_file_has_no_final_newline() {
        let file = format!("{ED}\n{RSA}");
        assert_eq!(
            written(added(file.as_bytes(), NEW)),
            format!("{ED}\n{RSA}\n{NEW}\n")
        );
        assert_eq!(
            written(added(format!("{ED}\n").as_bytes(), NEW)),
            format!("{ED}\n{NEW}\n")
        );
        assert_eq!(written(added(b"", NEW)), format!("{NEW}\n"));
    }

    /// Ключ, который уже есть в файле, второй раз не добавляется, как бы ни
    /// была записана его строка.
    #[test]
    fn a_key_that_is_already_there_is_not_added_twice() {
        let limited = format!("from=\"10.0.0.1\" {}", RSA.replace("bob@desk", "old name"));
        for present in [RSA.to_string(), format!("{RSA}\r"), limited] {
            assert_eq!(
                added(format!("{ED}\n{present}\n").as_bytes(), RSA),
                Err(AlreadyPresent { id: id(&present) }),
                "{present}"
            );
        }
        assert!(added(RSA.as_bytes(), RSA).is_err());
        // Закомментированный ключ не работает, и добавить его можно.
        assert!(added(format!("# {RSA}\n").as_bytes(), RSA).is_ok());
    }

    /// У каждого негодного текста своя причина.
    #[test]
    fn every_unusable_text_has_its_reason() {
        for (text, reason) in [
            ("", KeyReason::NotAKey),
            ("hello", KeyReason::NotAKey),
            ("not-a-key ssh-rsa", KeyReason::NotAKey),
            ("ssh-ed25519", KeyReason::Truncated),
            (&ED[..50], KeyReason::Truncated),
            (&format!("{ED}\n{RSA}"), KeyReason::SeveralLines),
            (
                &format!("{ED} {}", "x".repeat(KEY_LINE_LIMIT)),
                KeyReason::TooLong,
            ),
            ("PuTTY-User-Key-File-3: ssh-ed25519", KeyReason::PrivateKey),
            ("b3BlbnNzaC1rZXktdjEAAAAABG5vbmU", KeyReason::PrivateKey),
            (&format!("no-pty, no-user-rc {ED}"), KeyReason::BadOptions),
            (&format!("command=echo {ED}"), KeyReason::BadOptions),
            (&format!("expiry-time=\"soon\" {ED}"), KeyReason::BadOptions),
        ] {
            assert_eq!(validate_key(text).unwrap_err().reason, reason, "{text}");
        }
        // Пробелы, перевод строки и метка порядка байтов по краям не мешают.
        for text in [format!(" {ED}\r\n"), format!("\u{feff}{ED}\n")] {
            assert_eq!(validate_key(&text).unwrap().0, ED);
        }
        assert!(validate_key(&format!("from=\"10.0.0.1\",brand-new {RSA}")).is_ok());
        assert!(validate_key(&format!("{ED} my PRIVATE KEY laptop")).is_ok());
    }

    /// Настоящий сертификат от `ssh-keygen -s` назван сертификатом, а не
    /// повреждённым ключом.
    #[test]
    fn a_certificate_is_called_a_certificate() {
        const CERTIFICATE: &str = "ssh-ed25519-cert-v01@openssh.com AAAAIHNzaC1lZDI1NTE5LWNlcnQtdjAxQG9wZW5zc2guY29tAAAAIO903A1Ela/Msk1XHJ3caDdUz353kr0Z5WrdYP7aF1BxAAAAIJ1s9VWrVcLpKKzneNeaQaeqTRmh94tWrX3aze1ij1Q5AAAAAAAAAAAAAAABAAAABWFsaWNlAAAACQAAAAVhbGljZQAAAAAAAAAA//////////8AAAAAAAAAggAAABVwZXJtaXQtWDExLWZvcndhcmRpbmcAAAAAAAAAF3Blcm1pdC1hZ2VudC1mb3J3YXJkaW5nAAAAAAAAABZwZXJtaXQtcG9ydC1mb3J3YXJkaW5nAAAAAAAAAApwZXJtaXQtcHR5AAAAAAAAAA5wZXJtaXQtdXNlci1yYwAAAAAAAAAAAAAAMwAAAAtzc2gtZWQyNTUxOQAAACB40HSHovQQSohrZKfrRVdNLu12i8ozf/ZBtYVqPnzCAwAAAFMAAAALc3NoLWVkMjU1MTkAAABA8SzO4xs6L96i4DLKdWlLRT7UfoDQqj2k/FGoFFXYHZiC/4aNeC1f9XhzMvmzYgvjTBLpUiToRmkwuGIT6fSaAw== alice";
        assert_eq!(
            validate_key(CERTIFICATE).unwrap_err().reason,
            KeyReason::Certificate
        );
        assert_eq!(list_keys(CERTIFICATE.as_bytes()).len(), 0);
    }

    /// Ключ, который пустит не отсюда или неизвестно пустит ли, доступа не
    /// гарантирует: ни как последний, ни как та же пара в другой строке.
    #[test]
    fn a_doubtful_key_does_not_replace_a_sure_one() {
        let own = ConnectionKey::Known(find_key(ED.as_bytes()).unwrap().blob);
        for doubtful in ["from=\"10.0.0.1\"", "no-ptyy"] {
            let file = format!("{ED}\n{doubtful} {ED}\n");
            assert!(
                removed_by(file.as_bytes(), &id(ED), &[], &own).is_err(),
                "{doubtful}"
            );
        }
    }

    /// Закрытый ключ отклоняется, и ни одна его буква в отказ не попадает.
    #[test]
    fn a_private_key_is_refused_without_being_repeated() {
        for text in [
            "-----BEGIN OPENSSH PRIVATE KEY-----\nc2VjcmV0\n-----END OPENSSH PRIVATE KEY-----",
            "-----BEGIN RSA PRIVATE KEY-----\nc2VjcmV0",
            "-----BEGIN ENCRYPTED PRIVATE KEY----- c2VjcmV0",
        ] {
            let failure = validate_key(text).unwrap_err();
            assert_eq!(failure, KeyFailure::new(KeyReason::PrivateKey));
            let sent = serde_json::to_string(&AppError::from(failure)).unwrap();
            assert!(!sent.contains("c2VjcmV0"), "{sent}");
        }
    }

    /// Остальные строки файла сохраняются байт в байт.
    #[test]
    fn other_lines_are_kept_byte_for_byte() {
        let options = format!("from=\"10.0.0.0/8\",command=\"/usr/bin/backup  --all\" {RSA}");
        let file = format!("# team keys\n\n{options}\n   # indented comment\n{ED}\nк\n");
        let after_add = written(added(file.as_bytes(), NEW));
        assert_eq!(after_add, format!("{file}{NEW}\n"));
        // Ключ с `command=` обычным входом не пускает: нужно согласие.
        let after_remove = written(removed(file.as_bytes(), &id(ED), true));
        assert_eq!(
            after_remove,
            format!("# team keys\n\n{options}\n   # indented comment\nк\n")
        );

        // Байты не в UTF-8 в комментарии переживают обе правки.
        let mut raw = b"# \xEA\xEB\xFE\xF7\n".to_vec();
        raw.extend_from_slice(format!("{ED}\n{RSA}\n").as_bytes());
        let Ok(removed) = removed(&raw, &id(ED), false) else {
            panic!("expected a write")
        };
        assert!(removed.starts_with(b"# \xEA\xEB\xFE\xF7\n"));
        let Ok(added) = added(&raw, NEW) else {
            panic!("expected a write")
        };
        assert!(added.starts_with(&raw));
    }

    /// Удаляется только та строка, которая выбрана.
    #[test]
    fn removing_takes_only_the_exact_line() {
        let with_options = format!("no-pty {ED}");
        let file = format!("{ED}\n{with_options}\n{RSA}\n");
        assert_eq!(
            written(removed(file.as_bytes(), &id(ED), false)),
            format!("{with_options}\n{RSA}\n")
        );
        assert_eq!(
            written(removed(file.as_bytes(), &id(&with_options), false)),
            format!("{ED}\n{RSA}\n")
        );
        // Последнюю строку без перевода строки тоже можно удалить.
        let file = format!("{ED}\n{RSA}");
        assert_eq!(
            written(removed(file.as_bytes(), &id(RSA), false)),
            format!("{ED}\n")
        );
    }

    /// Показанный ключ удаляется при любых пробелах и кодировке строки.
    #[test]
    fn a_listed_key_can_be_removed_whatever_its_spaces_and_encoding() {
        // Пробел в конце строки и комментарий в CP1251: текстом такую строку
        // из интерфейса не назвать, идентификатором — можно.
        let mut file = format!("{ED} \n").into_bytes();
        let mut cyrillic = RSA.replace("bob@desk", "").into_bytes();
        cyrillic.extend_from_slice(b"\xEA\xEB\xFE\xF7");
        file.extend_from_slice(&cyrillic);
        file.extend_from_slice(b"\n");
        file.extend_from_slice(format!("\t{EC}\r\n").as_bytes());

        let keys = list_keys(&file);
        assert_eq!(keys.len(), 3);
        for key in &keys {
            let Ok(updated) = removed(&file, &key.id, false) else {
                panic!("{} was not removed", key.fingerprint);
            };
            let left = list_keys(&updated);
            assert_eq!(left.len(), 2, "{}", key.fingerprint);
            assert!(left.iter().all(|other| other.id != key.id));
        }
        // Остальные строки не меняются ни на байт.
        let Ok(updated) = removed(&file, &keys[0].id, false) else {
            panic!("expected a write")
        };
        assert_eq!(updated, file[format!("{ED} \n").len()..]);
    }

    /// Если ключа уже нет, об этом сообщается и ничего не пишется.
    #[test]
    fn a_key_that_is_gone_is_reported_and_nothing_is_written() {
        assert_eq!(
            removed(format!("{ED}\n").as_bytes(), &id(RSA), false),
            Err(NotRemoved::NotFound)
        );
        assert_eq!(removed(b"", &id(RSA), true), Err(NotRemoved::NotFound));
    }

    /// Удаление последнего ключа требует отдельного подтверждения.
    #[test]
    fn the_last_key_needs_its_own_confirmation() {
        let file = format!("# only one\n\n{ED}\n");
        assert_eq!(removed(file.as_bytes(), &id(ED), false), LAST);
        assert_eq!(
            written(removed(file.as_bytes(), &id(ED), true)),
            "# only one\n\n"
        );
        // На сервере два ключа: удаление одного из них обычное.
        let file = format!("{ED}\n{RSA}\n");
        assert_eq!(
            written(removed(file.as_bytes(), &id(ED), false)),
            format!("{RSA}\n")
        );
    }

    /// Посторонний текст не считается ещё одним ключом при проверке «последний ли».
    #[test]
    fn text_that_is_not_a_key_does_not_count_as_one_more_key() {
        // Рядом с единственным ключом лежит обрывок строки и случайный текст.
        let file = format!("{ED}\nXe6Q4XSlt+2TPTsK4Tl== bob@desk\nrandom text\n");
        assert_eq!(removed(file.as_bytes(), &id(ED), false), LAST);
    }

    /// Последний ли ключ, решает файл на сервере, а не список на экране.
    #[test]
    fn the_file_decides_what_the_last_key_is_not_the_list_on_screen() {
        // На экране ещё два ключа, но RSA уже удалён на сервере.
        let on_server = format!("{ED}\n");
        assert_eq!(removed(on_server.as_bytes(), &id(ED), false), LAST);
        // Один и тот же ключ дважды остаётся одним ключом.
        let duplicated = format!("{ED}\n{ED}\n");
        assert_eq!(removed(duplicated.as_bytes(), &id(ED), false), LAST);
    }

    /// Ключи, по которым обычным входом не пустят, оставшимися не считаются.
    #[test]
    fn keys_that_let_nobody_in_do_not_count_as_left() {
        for useless in [
            format!("expiry-time=\"20200101\" {RSA}"),
            format!("command=\"backup\" {RSA}"),
            format!("cert-authority {RSA}"),
            format!("no-pty, no-user-rc {RSA}"),
        ] {
            let file = format!("{ED}\n{useless}\n");
            assert_eq!(removed(file.as_bytes(), &id(ED), false), LAST, "{useless}");
        }
        // Ключ с незнакомым параметром или для другого адреса войти, может
        // быть, и даст, но не наверняка.
        for doubtful in ["brand-new", "from=\"10.0.0.1\"", "from=\"*.lan\""] {
            let file = format!("{ED}\n{doubtful} {RSA}\n");
            assert_eq!(
                removed(file.as_bytes(), &id(ED), false),
                Err(NotRemoved::NeedsConsent {
                    own: OwnKey::No,
                    last: true,
                    doubtful: true
                }),
                "{doubtful}"
            );
        }
        // Адрес этого подключения подходит: замена надёжная.
        let file = format!("{ED}\nfrom=\"192.0.2.0/24\" {RSA}\n");
        assert!(removed(file.as_bytes(), &id(ED), false).is_ok());
    }

    /// Ключ, которым вошло приложение, удаляется только с согласия.
    #[test]
    fn the_key_of_the_connection_needs_consent() {
        let own = ConnectionKey::Known(find_key(ED.as_bytes()).unwrap().blob);
        let file = format!("{ED}\n{RSA}\n");
        let asks = |own, last| {
            Err(NotRemoved::NeedsConsent {
                own,
                last,
                doubtful: false,
            })
        };
        let ask = |file: &str, accepted: &[KeyRisk], own: &ConnectionKey| {
            removed_by(file.as_bytes(), &id(ED), accepted, own)
        };
        assert_eq!(ask(&file, &[], &own), asks(OwnKey::Yes, false));
        assert_eq!(ask(&file, &[KeyRisk::Last], &own), asks(OwnKey::Yes, false));
        assert!(ask(&file, &[KeyRisk::Own], &own).is_ok());
        assert!(removed_by(file.as_bytes(), &id(RSA), &[], &own).is_ok());
        // Не узнанный ключ может оказаться тем самым.
        assert_eq!(
            ask(&file, &[], &ConnectionKey::Unknown),
            asks(OwnKey::Unknown, false)
        );
        // Он же и последний: нужны оба согласия.
        let alone = format!("{ED}\n");
        assert_eq!(ask(&alone, &[KeyRisk::Own], &own), asks(OwnKey::Yes, true));
        assert!(ask(&alone, &[KeyRisk::Own, KeyRisk::Last], &own).is_ok());
        // Тот же ключ остаётся в другой строке, и доступ сохраняется…
        let twice = format!("{ED}\n{}\n", ED.replace("alice", "again"));
        assert!(ask(&twice, &[], &own).is_ok());
        // …но не тогда, когда та строка не пускает.
        let useless = format!("{ED}\ncommand=\"x\" {ED}\n{RSA}\n");
        assert_eq!(ask(&useless, &[], &own), asks(OwnKey::Yes, false));
    }

    /// Строку, которая ключом не является, по идентификатору не удалить.
    #[test]
    fn a_line_that_is_not_a_key_cannot_be_removed() {
        let file = format!("{ED}\n{RSA}\n# note\n");
        assert_eq!(
            removed(file.as_bytes(), &id("# note"), true),
            Err(NotRemoved::NotFound)
        );
    }
}
