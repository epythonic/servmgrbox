//! Правка `authorized_keys`: новое содержимое считается в памяти по байтам
//! файла, а сам файл подменяется целиком через `remote_write`.

use super::line::{key_lines, line_id, line_text, parse_key_line};
use super::{key_file, AUTHORIZED_KEYS_LIMIT};
use crate::models::KeyActionResult;
use crate::remote_write::{
    read_remote_bytes, replace_file, sha256_hex, write_failure, Expected, Links, NewFileMode,
    Remote as _, ReplaceOutcome, SshRemote, Verify,
};
use std::sync::{atomic::AtomicBool, Arc};

/// Предел длины строки добавляемого ключа.
const KEY_LINE_LIMIT: usize = 20_000;

/// Что нужно сделать с файлом ключей.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction<'a> {
    /// Добавить строку с открытым ключом.
    Add { key: &'a str },
    /// Удалить строку с этим идентификатором (см. `line_id`).
    Remove { id: &'a str },
}

/// Что сделала бы правка `authorized_keys`. Вычисляется по байтам файла, без
/// обращения к серверу и без изменения других строк.
#[derive(Debug, PartialEq, Eq)]
enum KeyEdit {
    /// Новое содержимое файла.
    Write(Vec<u8>),
    /// Ключ уже есть; записывать нечего.
    AlreadyPresent,
    /// Удаляемого ключа в файле нет.
    NotFound,
    /// После удаления не осталось бы ни одного ключа.
    LastKey,
}

/// Добавляет ключ отдельной строкой в конец файла.
fn add_key(file: &[u8], key: &str) -> KeyEdit {
    if key_lines(file).any(|line| line_text(line) == key.as_bytes()) {
        return KeyEdit::AlreadyPresent;
    }
    let mut updated = file.to_vec();
    // Последняя строка без перевода строки иначе склеилась бы с новым ключом,
    // и оба перестали бы работать.
    if !updated.is_empty() && !updated.ends_with(b"\n") {
        updated.push(b'\n');
    }
    updated.extend_from_slice(key.as_bytes());
    updated.push(b'\n');
    KeyEdit::Write(updated)
}

/// Удаляет строки с этим идентификатором. Без `allow_last` отказывается
/// убирать последний оставшийся ключ; оставшиеся ключи считаются тем же
/// разбором, что и в списке.
fn remove_key(file: &[u8], id: &str, allow_last: bool) -> KeyEdit {
    let mut updated = Vec::with_capacity(file.len());
    let mut removed = false;
    let mut keys_left = 0;
    for line in key_lines(file) {
        if line_id(line) == id {
            removed = true;
            continue;
        }
        if parse_key_line(line).is_some() {
            keys_left += 1;
        }
        updated.extend_from_slice(line);
    }
    if !removed {
        KeyEdit::NotFound
    } else if keys_left == 0 && !allow_last {
        KeyEdit::LastKey
    } else {
        KeyEdit::Write(updated)
    }
}

/// Проверяет действие до обращения к серверу. Возвращает текст ошибки для
/// пользователя.
pub(super) fn validate(action: &KeyAction<'_>) -> Result<(), String> {
    match action {
        KeyAction::Add { key } => {
            if key.is_empty() || key.contains(['\n', '\r', '\0']) || key.len() > KEY_LINE_LIMIT {
                return Err("Enter a single-line OpenSSH public key".to_string());
            }
            if parse_key_line(key.as_bytes()).is_none() {
                return Err("Enter a valid OpenSSH public key".to_string());
            }
        }
        KeyAction::Remove { id } => {
            if id.len() != 64 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err("Refresh the key list and try again".to_string());
            }
        }
    }
    Ok(())
}

/// Выполняет правку на уже открытом соединении. Если файла ещё нет, создаёт
/// `~/.ssh` с правами `700` и файл с правами `600`: иначе sshd откажется
/// принимать ключи.
pub(super) fn edit_authorized_keys(
    remote: &mut SshRemote<'_>,
    cancellation: Option<&Arc<AtomicBool>>,
    action: &KeyAction<'_>,
    confirm_last: bool,
) -> Result<KeyActionResult, String> {
    let (ssh_directory, path) = key_file(remote)?;
    let existing = if remote.exists(&path)? {
        Some(read_remote_bytes(
            remote.sftp(),
            &path,
            AUTHORIZED_KEYS_LIMIT,
            cancellation,
        )?)
    } else {
        None
    };
    let file = existing.as_deref().unwrap_or_default();
    let edit = match action {
        KeyAction::Add { key } => add_key(file, key),
        KeyAction::Remove { id } => remove_key(file, id, confirm_last),
    };
    let updated = match edit {
        KeyEdit::Write(updated) => updated,
        KeyEdit::AlreadyPresent => return Ok(KeyActionResult::AlreadyPresent),
        KeyEdit::NotFound => return Ok(KeyActionResult::NotFound),
        KeyEdit::LastKey => return Ok(KeyActionResult::LastKey),
    };
    let expected = match &existing {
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
    let sum = sha256_hex(&updated);
    let outcome = replace_file(
        remote,
        &path,
        &expected,
        NewFileMode::Private,
        Links::Follow,
        &mut |writer| {
            writer
                .write_all(&updated)
                .map_err(|error| format!("Could not upload the key file: {error}"))?;
            Ok(Verify::Sha256(sum.clone()))
        },
    )?;
    match outcome {
        ReplaceOutcome::Written { .. } => Ok(KeyActionResult::Done),
        // Кто-то другой изменил файл между чтением и подменой.
        ReplaceOutcome::Changed { .. } | ReplaceOutcome::Exists => Ok(KeyActionResult::Changed),
        other => Err(write_failure(&path, &other).unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::line::tests::{EC, ED, NEW, RSA};
    use super::super::list_keys;
    use super::*;

    /// Содержимое файла после правки; падает, если правка ничего не пишет.
    fn written(edit: KeyEdit) -> String {
        match edit {
            KeyEdit::Write(bytes) => String::from_utf8(bytes).unwrap(),
            other => panic!("expected a write, got {other:?}"),
        }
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
            written(add_key(file.as_bytes(), NEW)),
            format!("{ED}\n{RSA}\n{NEW}\n")
        );
        assert_eq!(
            written(add_key(format!("{ED}\n").as_bytes(), NEW)),
            format!("{ED}\n{NEW}\n")
        );
        assert_eq!(written(add_key(b"", NEW)), format!("{NEW}\n"));
    }

    /// Ключ, который уже есть в файле, второй раз не добавляется.
    #[test]
    fn a_key_that_is_already_there_is_not_added_twice() {
        assert_eq!(
            add_key(format!("{ED}\n{RSA}\n").as_bytes(), RSA),
            KeyEdit::AlreadyPresent
        );
        assert_eq!(add_key(RSA.as_bytes(), RSA), KeyEdit::AlreadyPresent);
        assert_eq!(
            add_key(format!("{RSA}\r\n").as_bytes(), RSA),
            KeyEdit::AlreadyPresent
        );
    }

    /// Добавить можно только настоящий ключ.
    #[test]
    fn only_a_real_key_can_be_added() {
        assert!(validate(&KeyAction::Add { key: ED }).is_ok());
        assert!(validate(&KeyAction::Add {
            key: &format!("from=\"10.0.0.1\" {RSA}")
        })
        .is_ok());
        for key in ["", "not-a-key ssh-rsa", "ssh-rsa AAAA", "ssh-ed25519"] {
            assert!(validate(&KeyAction::Add { key }).is_err(), "{key:?}");
        }
        assert!(validate(&KeyAction::Add {
            key: &format!("{ED}\n{RSA}")
        })
        .is_err());
        assert!(validate(&KeyAction::Remove { id: &id(ED) }).is_ok());
        assert!(validate(&KeyAction::Remove { id: ED }).is_err());
    }

    /// Остальные строки файла сохраняются байт в байт.
    #[test]
    fn other_lines_are_kept_byte_for_byte() {
        let options = format!("from=\"10.0.0.0/8\",command=\"/usr/bin/backup  --all\" {RSA}");
        let file = format!("# team keys\n\n{options}\n   # indented comment\n{ED}\nк\n");
        let after_add = written(add_key(file.as_bytes(), NEW));
        assert_eq!(after_add, format!("{file}{NEW}\n"));
        let after_remove = written(remove_key(file.as_bytes(), &id(ED), false));
        assert_eq!(
            after_remove,
            format!("# team keys\n\n{options}\n   # indented comment\nк\n")
        );

        // Байты не в UTF-8 в комментарии переживают обе правки.
        let mut raw = b"# \xEA\xEB\xFE\xF7\n".to_vec();
        raw.extend_from_slice(format!("{ED}\n{RSA}\n").as_bytes());
        let KeyEdit::Write(removed) = remove_key(&raw, &id(ED), false) else {
            panic!("expected a write")
        };
        assert!(removed.starts_with(b"# \xEA\xEB\xFE\xF7\n"));
        let KeyEdit::Write(added) = add_key(&raw, NEW) else {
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
            written(remove_key(file.as_bytes(), &id(ED), false)),
            format!("{with_options}\n{RSA}\n")
        );
        assert_eq!(
            written(remove_key(file.as_bytes(), &id(&with_options), false)),
            format!("{ED}\n{RSA}\n")
        );
        // Последнюю строку без перевода строки тоже можно удалить.
        let file = format!("{ED}\n{RSA}");
        assert_eq!(
            written(remove_key(file.as_bytes(), &id(RSA), false)),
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
            let KeyEdit::Write(updated) = remove_key(&file, &key.id, false) else {
                panic!("{} was not removed", key.fingerprint);
            };
            let left = list_keys(&updated);
            assert_eq!(left.len(), 2, "{}", key.fingerprint);
            assert!(left.iter().all(|other| other.id != key.id));
        }
        // Остальные строки не меняются ни на байт.
        let KeyEdit::Write(updated) = remove_key(&file, &keys[0].id, false) else {
            panic!("expected a write")
        };
        assert_eq!(updated, file[format!("{ED} \n").len()..]);
    }

    /// Если ключа уже нет, об этом сообщается и ничего не пишется.
    #[test]
    fn a_key_that_is_gone_is_reported_and_nothing_is_written() {
        assert_eq!(
            remove_key(format!("{ED}\n").as_bytes(), &id(RSA), false),
            KeyEdit::NotFound
        );
        assert_eq!(remove_key(b"", &id(RSA), true), KeyEdit::NotFound);
    }

    /// Удаление последнего ключа требует отдельного подтверждения.
    #[test]
    fn the_last_key_needs_its_own_confirmation() {
        let file = format!("# only one\n\n{ED}\n");
        assert_eq!(
            remove_key(file.as_bytes(), &id(ED), false),
            KeyEdit::LastKey
        );
        assert_eq!(
            written(remove_key(file.as_bytes(), &id(ED), true)),
            "# only one\n\n"
        );
        // На сервере два ключа: удаление одного из них обычное.
        let file = format!("{ED}\n{RSA}\n");
        assert_eq!(
            written(remove_key(file.as_bytes(), &id(ED), false)),
            format!("{RSA}\n")
        );
    }

    /// Посторонний текст не считается ещё одним ключом при проверке «последний ли».
    #[test]
    fn text_that_is_not_a_key_does_not_count_as_one_more_key() {
        // Рядом с единственным ключом лежит обрывок строки и случайный текст.
        let file = format!("{ED}\nXe6Q4XSlt+2TPTsK4Tl== bob@desk\nrandom text\n");
        assert_eq!(
            remove_key(file.as_bytes(), &id(ED), false),
            KeyEdit::LastKey
        );
    }

    /// Последний ли ключ, решает файл на сервере, а не список на экране.
    #[test]
    fn the_file_decides_what_the_last_key_is_not_the_list_on_screen() {
        // На экране ещё два ключа, но RSA уже удалён на сервере.
        let on_server = format!("{ED}\n");
        assert_eq!(
            remove_key(on_server.as_bytes(), &id(ED), false),
            KeyEdit::LastKey
        );
        // Один и тот же ключ дважды остаётся одним ключом.
        let duplicated = format!("{ED}\n{ED}\n");
        assert_eq!(
            remove_key(duplicated.as_bytes(), &id(ED), false),
            KeyEdit::LastKey
        );
    }
}
