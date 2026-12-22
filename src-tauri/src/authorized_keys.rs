//! Раздел «SSH-ключи»: список ключей подключённого пользователя, добавление
//! и удаление.
//!
//! Файл `~/.ssh/authorized_keys` решает, кто может войти на сервер, поэтому
//! он читается по SFTP, разбирается и правится в памяти на уровне байтов и
//! заменяется целиком через `remote_write`: при любом сбое файл остаётся
//! прежним. Удаление последнего ключа требует отдельного согласия, и
//! «последний» определяется по файлу на сервере, а не по списку на экране.
//!
//! Список, подсчёт оставшихся ключей и удаление опираются на один разбор
//! строки (`parse_key_line`), поэтому «ключ» везде значит одно и то же.
//! Программы на сервере для этого не нужны: отпечаток считается здесь.

use crate::models::{AuthorizedKey, KeyActionResult};
use crate::remote_write::{
    read_remote_bytes, replace_file, sha256_hex, write_failure, Expected, Links, NewFileMode,
    Remote as _, ReplaceOutcome, SshRemote, Verify,
};
use crate::ssh::with_client;
use crate::storage::Store;
use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
    Engine as _,
};
use sha2::{Digest, Sha256};
use std::sync::{atomic::AtomicBool, Arc};

/// Предел размера файла ключей. Тысячи ключей укладываются в него с запасом.
const AUTHORIZED_KEYS_LIMIT: usize = 1024 * 1024;
/// Сколько ключей показывается в списке.
const LISTED_KEYS_LIMIT: usize = 1_000;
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

/// Ключ, найденный в строке файла.
#[derive(Debug, PartialEq, Eq)]
struct KeyLine {
    /// Тип ключа, например `ssh-ed25519`.
    kind: String,
    /// Отпечаток в том виде, в каком его печатает `ssh-keygen -l`.
    fingerprint: String,
    /// Комментарий после ключа; байты не в UTF-8 заменены при показе.
    comment: String,
}

/// Строки файла вместе с их переводами строки.
fn key_lines(file: &[u8]) -> impl Iterator<Item = &[u8]> {
    file.split_inclusive(|byte| *byte == b'\n')
}

/// Строка без завершающего перевода строки, в том числе в виде CRLF.
fn line_text(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Идентификатор строки: SHA-256 её байтов без перевода строки. По нему
/// интерфейс называет ключ при удалении, поэтому пробелы по краям и байты
/// не в UTF-8 ничему не мешают.
fn line_id(line: &[u8]) -> String {
    sha256_hex(line_text(line))
}

/// Делит строку на поля по пробелам и табуляции. Внутри двойных кавычек
/// разделители поле не разрывают: так записываются параметры вроде
/// `command="a b"`.
fn fields(text: &[u8]) -> Vec<&[u8]> {
    let mut fields = Vec::new();
    let mut start = None;
    let mut quoted = false;
    for (index, byte) in text.iter().enumerate() {
        let escaped = index > 0 && text[index - 1] == b'\\';
        if *byte == b'"' && !escaped {
            quoted = !quoted;
        }
        if matches!(byte, b' ' | b'\t') && !quoted {
            if let Some(from) = start.take() {
                fields.push(&text[from..index]);
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(from) = start {
        fields.push(&text[from..]);
    }
    fields
}

/// Имя типа, записанное в начале данных ключа: четыре байта длины и строка.
fn embedded_type(blob: &[u8]) -> Option<&[u8]> {
    let length = u32::from_be_bytes(blob.get(..4)?.try_into().ok()?) as usize;
    blob.get(4..4usize.checked_add(length)?)
}

/// Находит в строке ключ. Строка считается ключом, только если в ней есть
/// поле с типом ключа, а за ним данные в base64, внутри которых записан тот
/// же тип. Комментарии, пустые строки и любой другой текст ключом не
/// считаются. Перед типом могут стоять параметры.
fn parse_key_line(line: &[u8]) -> Option<KeyLine> {
    let text = line_text(line).trim_ascii();
    if text.is_empty() || text.starts_with(b"#") {
        return None;
    }
    let fields = fields(text);
    for (index, field) in fields.iter().enumerate() {
        let looks_like_a_type = [&b"ssh-"[..], b"ecdsa-", b"sk-"]
            .iter()
            .any(|prefix| field.starts_with(prefix));
        if !looks_like_a_type {
            continue;
        }
        let Some(blob) = fields
            .get(index + 1)
            .and_then(|data| STANDARD.decode(data).ok())
        else {
            continue;
        };
        if embedded_type(&blob) != Some(field) {
            continue;
        }
        let comment = fields[index + 2..]
            .iter()
            .map(|part| String::from_utf8_lossy(part))
            .collect::<Vec<_>>()
            .join(" ");
        return Some(KeyLine {
            kind: String::from_utf8_lossy(field).to_string(),
            fingerprint: format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&blob))),
            comment,
        });
    }
    None
}

/// Список ключей из содержимого файла. Строки, которые не являются ключами,
/// пропускаются и остальным не мешают.
fn list_keys(file: &[u8]) -> Vec<AuthorizedKey> {
    key_lines(file)
        .filter_map(|line| {
            let parsed = parse_key_line(line)?;
            Some(AuthorizedKey {
                id: line_id(line),
                kind: parsed.kind,
                fingerprint: parsed.fingerprint,
                comment: parsed.comment,
                key: String::from_utf8_lossy(line_text(line)).to_string(),
            })
        })
        .take(LISTED_KEYS_LIMIT)
        .collect()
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
fn validate(action: &KeyAction<'_>) -> Result<(), String> {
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

/// Путь к каталогу `~/.ssh` и к файлу ключей в нём.
fn key_file(
    remote: &mut SshRemote<'_>,
) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let ssh_directory = remote.home()?.join(".ssh");
    let path = ssh_directory.join("authorized_keys");
    Ok((ssh_directory, path))
}

/// Список ключей из `~/.ssh/authorized_keys` подключённого пользователя.
/// Если файла нет, список пуст.
pub fn authorized_keys(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<AuthorizedKey>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let cancellation = client.cancellation_token();
        let mut remote = SshRemote::new(client)?;
        let (_, path) = key_file(&mut remote)?;
        if !remote.exists(&path)? {
            return Ok(Vec::new());
        }
        let file = read_remote_bytes(
            remote.sftp(),
            &path,
            AUTHORIZED_KEYS_LIMIT,
            cancellation.as_ref(),
        )?;
        Ok(list_keys(&file))
    })
}

/// Добавляет или удаляет один ключ в `authorized_keys` подключённого
/// пользователя.
///
/// Файл читается, правится в памяти и подменяется, только если не изменился
/// за это время. `confirm_last` разрешает удалить единственный оставшийся
/// ключ; без него такое удаление возвращает `LastKey` и ничего не пишет.
pub fn authorized_key_action(
    store: &Store,
    server_id: &str,
    action: KeyAction<'_>,
    confirm_last: bool,
    operation_id: Option<&str>,
) -> Result<KeyActionResult, String> {
    let action = match action {
        KeyAction::Add { key } => KeyAction::Add { key: key.trim() },
        remove => remove,
    };
    validate(&action)?;
    with_client(store, server_id, operation_id, |client, _| {
        let cancellation = client.cancellation_token();
        let mut remote = SshRemote::new(client)?;
        edit_authorized_keys(&mut remote, cancellation.as_ref(), &action, confirm_last)
    })
}

/// Выполняет правку на уже открытом соединении. Если файла ещё нет, создаёт
/// `~/.ssh` с правами `700` и файл с правами `600`: иначе sshd откажется
/// принимать ключи.
fn edit_authorized_keys(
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
    use super::*;

    // Настоящие ключи, созданные `ssh-keygen`; отпечатки взяты из `ssh-keygen -lf`.
    pub(super) const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILEIqt8+aS6DEPGXviwxgn7zpnL/FcV9WGXOmsnbMwJp alice@laptop";
    pub(super) const ED_PRINT: &str = "SHA256:2jKFA86Fz1F5jlx8QiNjFggaS2/xuhd6oyQTkGxLStw";
    pub(super) const RSA: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAAAgQDGTIH/hnVqtXWuRbojEUqTMUwkPWQF4PvsnhE3qmPOc2o+Xe6Q4XSlt+2TPTsK4Tl+eh5QYtgnvQZ3COXUbyYR5uVqe3uAgEahFSdOjf5i+cefMQKa7usWp3y0QHZKEev6WPXnhBDq8L/jOGZJPtn+cUU95fm1hCuHHSfXYo2mnQ== bob@desk";
    pub(super) const RSA_PRINT: &str = "SHA256:kVzpGY4I+gldlORng6hbpcnrv1VF6FQb29xnFVzAZT8";
    pub(super) const EC: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBFwcyZdTZ8OtSgiq8nNPQIAfh2CxQIj29mYBcPHlt90VlHte1rGibrjfDDTgQb9zC8A+VNLa0dGMwTE0rL7yjVA= dan@host";
    pub(super) const EC_PRINT: &str = "SHA256:PITzQmELtjpMVHksX6ZzR2Je+Ex5NKeQcUMWNJWomg0";
    pub(super) const NEW: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJuhzRNfih2YHLj28h7+8HwGHsq1SQaI/OB43+RlMUQ7 carol@phone";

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

    /// Строка с ключом типа, для которого нет настоящего образца: данные
    /// собраны вручную, внутри записан тот же тип.
    fn synthetic(kind: &str) -> String {
        let mut blob = (kind.len() as u32).to_be_bytes().to_vec();
        blob.extend_from_slice(kind.as_bytes());
        blob.extend_from_slice(&[7; 40]);
        format!("{kind} {} token", STANDARD.encode(blob))
    }

    /// Отпечатки совпадают с выводом `ssh-keygen -lf`.
    #[test]
    fn fingerprints_match_ssh_keygen() {
        for (line, print, kind, comment) in [
            (ED, ED_PRINT, "ssh-ed25519", "alice@laptop"),
            (RSA, RSA_PRINT, "ssh-rsa", "bob@desk"),
            (EC, EC_PRINT, "ecdsa-sha2-nistp256", "dan@host"),
        ] {
            let parsed = parse_key_line(line.as_bytes()).unwrap();
            assert_eq!(parsed.fingerprint, print);
            assert_eq!(parsed.kind, kind);
            assert_eq!(parsed.comment, comment);
        }
    }

    /// Параметры перед ключом пропускаются, даже с пробелами в кавычках.
    #[test]
    fn options_before_the_key_are_skipped_even_with_spaces_in_quotes() {
        for options in [
            "from=\"10.0.0.1\"",
            "command=\"/usr/bin/backup  --all\",no-pty",
            "command=\"echo \\\"ssh-rsa x\\\" y\"",
            "no-pty\tno-agent-forwarding",
        ] {
            let parsed = parse_key_line(format!("{options} {RSA}").as_bytes()).unwrap();
            assert_eq!(parsed.kind, "ssh-rsa", "{options}");
            assert_eq!(parsed.fingerprint, RSA_PRINT, "{options}");
            assert_eq!(parsed.comment, "bob@desk", "{options}");
        }
        let hardware = synthetic("sk-ssh-ed25519@openssh.com");
        assert_eq!(
            parse_key_line(hardware.as_bytes()).unwrap().kind,
            "sk-ssh-ed25519@openssh.com"
        );
    }

    /// Посторонний текст ключом не считается.
    #[test]
    fn text_that_is_not_a_key_is_not_a_key() {
        for line in [
            "",
            "   ",
            "# ssh-ed25519 AAAA comment",
            "not a key line",
            "not-a-key ssh-rsa",
            "ssh-rsa",
            "ssh-rsa not-base64!",
            // Данные настоящие, но тип в строке другой.
            &ED.replace("ssh-ed25519", "ssh-rsa"),
            // Обрывок перенесённой строки.
            "Xe6Q4XSlt+2TPTsK4Tl+eh5QYtgnvQZ3COXUbyYR5uVqe3uAgEahFSdOjf5i== bob@desk",
        ] {
            assert_eq!(parse_key_line(line.as_bytes()), None, "{line:?}");
        }
    }

    /// Мусорные строки не мешают показать ключи.
    #[test]
    fn junk_lines_do_not_hide_the_keys() {
        let file = format!("{ED}\nfrom=\"10.0.0.1\" {RSA}\nrandom text\n{EC}\n   \n");
        let keys = list_keys(file.as_bytes());
        assert_eq!(keys.len(), 3);
        assert_eq!(keys[0].fingerprint, ED_PRINT);
        assert_eq!(keys[1].kind, "ssh-rsa");
        assert_eq!(keys[1].comment, "bob@desk");
        assert_eq!(keys[1].key, format!("from=\"10.0.0.1\" {RSA}"));
        assert_eq!(keys[2].fingerprint, EC_PRINT);
        assert_ne!(keys[0].id, keys[1].id);
        // Последняя строка без перевода строки тоже ключ.
        assert_eq!(list_keys(format!("{ED}\n{RSA}").as_bytes()).len(), 2);
        assert!(list_keys(b"").is_empty());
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

/// Сквозные тесты на настоящем sshd; как их запускать, описано в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::tests::{EC, EC_PRINT, ED, ED_PRINT, RSA, RSA_PRINT};
    use super::*;
    use crate::ssh::SshClient;

    /// Два теста, одновременно создающие пользователей на одном сервере,
    /// могут получить один uid, поэтому они идут по очереди.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Входит под новым пользователем без `~/.ssh`, чтобы ключи root не
    /// затрагивались. Возвращает соединение пользователя и соединение root.
    fn fresh_user(name: &str) -> (SshClient, SshClient) {
        let connect = |user: &str, password: &str| {
            SshClient::connect_for_tests("127.0.0.1:2222", user, password)
                .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up")
        };
        let mut root = connect("root", "servmgrbox123");
        root.exec_ok(&format!(
            "deluser --remove-home {name} >/dev/null 2>&1; delgroup {name} >/dev/null 2>&1; rm -rf /home/{name}; adduser -D {name} && echo '{name}:keys-test-1' | chpasswd 2>/dev/null"
        ))
        .unwrap();
        (connect(name, "keys-test-1"), root)
    }

    /// Выполняет действие над ключом от имени подключённого пользователя.
    fn act(client: &mut SshClient, action: &str, key: &str, confirm_last: bool) -> KeyActionResult {
        let id = line_id(key.as_bytes());
        let action = match action {
            "add" => KeyAction::Add { key },
            _ => KeyAction::Remove { id: &id },
        };
        validate(&action).unwrap();
        let mut remote = SshRemote::new(client).unwrap();
        edit_authorized_keys(&mut remote, None, &action, confirm_last).unwrap()
    }

    /// Читает список ключей так же, как это делает команда приложения.
    fn listed(client: &mut SshClient) -> Vec<AuthorizedKey> {
        let mut remote = SshRemote::new(client).unwrap();
        let (_, path) = key_file(&mut remote).unwrap();
        if !remote.exists(&path).unwrap() {
            return Vec::new();
        }
        let file = read_remote_bytes(remote.sftp(), &path, AUTHORIZED_KEYS_LIMIT, None).unwrap();
        list_keys(&file)
    }

    /// На сервере: список ключей совпадает с `ssh-keygen` и переживает мусорные строки.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_key_list_matches_ssh_keygen_and_survives_junk() {
        let _turn = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (mut user, mut root) = fresh_user("keys3");
        assert!(listed(&mut user).is_empty());

        // Ключ с пробелом в конце строки, ключ с параметрами, комментарий в
        // CP1251 и мусор последней строкой без перевода строки.
        root.exec_ok(&format!(
            "mkdir -m 700 /home/keys3/.ssh && printf '%s \\n%s\\n%s \\352\\353\\n   \\nrandom text' '{ED}' 'from=\"10.0.0.1\" {RSA}' '{EC}' >/home/keys3/.ssh/authorized_keys && chown -R keys3 /home/keys3/.ssh && chmod 600 /home/keys3/.ssh/authorized_keys"
        ))
        .unwrap();
        let keys = listed(&mut user);
        assert_eq!(
            keys.iter()
                .map(|key| key.fingerprint.as_str())
                .collect::<Vec<_>>(),
            [ED_PRINT, RSA_PRINT, EC_PRINT]
        );

        // Те же отпечатки печатает ssh-keygen на сервере, если он там есть.
        root.exec_ok("command -v ssh-keygen >/dev/null || apk add --no-cache openssh-keygen >/dev/null 2>&1; true")
            .unwrap();
        let printed = root
            .exec_ok("head -n 3 /home/keys3/.ssh/authorized_keys | ssh-keygen -lf - | awk '{print $2}' | tr '\\n' ' '")
            .unwrap();
        assert_eq!(printed.trim(), format!("{ED_PRINT} {RSA_PRINT} {EC_PRINT}"));

        // Ключ с пробелом в конце и ключ с комментарием не в UTF-8 удаляются.
        let before = root
            .exec_ok("cat /home/keys3/.ssh/authorized_keys | wc -c")
            .unwrap();
        for index in [0, 2] {
            let mut remote = SshRemote::new(&mut user).unwrap();
            let result = edit_authorized_keys(
                &mut remote,
                None,
                &KeyAction::Remove {
                    id: &keys[index].id,
                },
                false,
            )
            .unwrap();
            assert_eq!(result, KeyActionResult::Done, "key {index}");
        }
        let left = listed(&mut user);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].fingerprint, RSA_PRINT);
        assert_ne!(
            root.exec_ok("cat /home/keys3/.ssh/authorized_keys | wc -c")
                .unwrap(),
            before
        );
        // Рядом остался посторонний текст, но ключ один: нужно согласие.
        let mut remote = SshRemote::new(&mut user).unwrap();
        let result = edit_authorized_keys(
            &mut remote,
            None,
            &KeyAction::Remove { id: &left[0].id },
            false,
        )
        .unwrap();
        assert_eq!(result, KeyActionResult::LastKey);
    }

    /// На сервере: первый ключ создаёт закрытые `.ssh` и `authorized_keys`.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_first_key_creates_a_private_directory_and_file() {
        let _turn = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (mut user, mut root) = fresh_user("keys1");
        assert_eq!(
            act(&mut user, "remove", ED, false),
            KeyActionResult::NotFound
        );
        assert_eq!(act(&mut user, "add", ED, false), KeyActionResult::Done);
        let modes = root
            .exec_ok(
                "stat -c '%U:%a' /home/keys1/.ssh /home/keys1/.ssh/authorized_keys | tr '\\n' ' '",
            )
            .unwrap();
        assert_eq!(modes.trim(), "keys1:700 keys1:600");
        assert_eq!(
            act(&mut user, "add", ED, false),
            KeyActionResult::AlreadyPresent
        );
        assert_eq!(
            root.exec_ok("cat /home/keys1/.ssh/authorized_keys")
                .unwrap(),
            format!("{ED}\n")
        );
    }

    /// На сервере: ключи добавляются и удаляются, не задевая остальные строки.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_keys_are_added_and_removed_without_touching_other_lines() {
        let _turn = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (mut user, mut root) = fresh_user("keys2");
        // Файл написан вручную и не заканчивается переводом строки.
        root.exec_ok(&format!(
            "mkdir -m 700 /home/keys2/.ssh && printf '# mine\\n%s' '{ED}' >/home/keys2/.ssh/authorized_keys && chown -R keys2 /home/keys2/.ssh && chmod 600 /home/keys2/.ssh/authorized_keys"
        ))
        .unwrap();
        assert_eq!(act(&mut user, "add", RSA, false), KeyActionResult::Done);
        assert_eq!(
            root.exec_ok("cat /home/keys2/.ssh/authorized_keys")
                .unwrap(),
            format!("# mine\n{ED}\n{RSA}\n")
        );
        assert_eq!(act(&mut user, "remove", ED, false), KeyActionResult::Done);
        assert_eq!(
            act(&mut user, "remove", ED, false),
            KeyActionResult::NotFound
        );
        // Остался один ключ: без отдельного согласия отказ, файл не тронут.
        assert_eq!(
            act(&mut user, "remove", RSA, false),
            KeyActionResult::LastKey
        );
        assert_eq!(
            root.exec_ok("cat /home/keys2/.ssh/authorized_keys")
                .unwrap(),
            format!("# mine\n{RSA}\n")
        );
        assert_eq!(act(&mut user, "remove", RSA, true), KeyActionResult::Done);
        assert_eq!(
            root.exec_ok("cat /home/keys2/.ssh/authorized_keys")
                .unwrap(),
            "# mine\n"
        );
        let state = root
            .exec_ok(
                "stat -c '%U:%a' /home/keys2/.ssh/authorized_keys; ls -A /home/keys2/.ssh | wc -l",
            )
            .unwrap();
        assert_eq!(
            state.split_whitespace().collect::<Vec<_>>(),
            ["keys2:600", "1"]
        );
    }
}
