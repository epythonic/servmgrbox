//! Раздел «SSH-ключи»: список ключей подключённого пользователя, добавление
//! и удаление.
//!
//! Файл `~/.ssh/authorized_keys` решает, кто может войти на сервер, поэтому
//! он правится в памяти на уровне байтов и заменяется целиком через
//! `remote_write`: при любом сбое файл остаётся прежним. Удаление последнего
//! ключа требует отдельного согласия, и «последний» определяется по файлу на
//! сервере, а не по списку на экране.

use crate::models::{AuthorizedKey, KeyActionResult};
use crate::remote_write::{
    read_remote_bytes, replace_file, sha256_hex, write_failure, Expected, Remote as _,
    ReplaceOutcome, SshRemote, Verify,
};
use crate::ssh::with_client;
use crate::storage::Store;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{atomic::AtomicBool, Arc};

/// Предел размера файла ключей. Тысячи ключей укладываются в него с запасом.
const AUTHORIZED_KEYS_LIMIT: usize = 1024 * 1024;
/// Читает ключи и печатает строки вида «отпечаток, табуляция, строка файла».
/// Отпечаток считает `ssh-keygen` на сервере; без него список не строится.
const LIST_COMMAND: &str = r#"if ! command -v ssh-keygen >/dev/null 2>&1; then echo 'SSH key inspection requires ssh-keygen, which is not installed on this server' >&2; exit 69; fi; test ! -f ~/.ssh/authorized_keys || while IFS= read -r line || [ -n "$line" ]; do case "$line" in ''|'#'*) continue;; esac; fingerprint=$(printf '%s\n' "$line" | ssh-keygen -lf - 2>/dev/null | awk '{print $2}'); [ -n "$fingerprint" ] && printf '%s\t%s\n' "$fingerprint" "$line"; done < ~/.ssh/authorized_keys"#;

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

/// Строки файла вместе с их переводами строки.
fn key_lines(file: &[u8]) -> impl Iterator<Item = &[u8]> {
    file.split_inclusive(|byte| *byte == b'\n')
}

/// Строка без завершающего перевода строки, в том числе в виде CRLF.
fn line_text(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Содержит ли строка ключ, а не пустоту или комментарий.
fn is_key_line(line: &[u8]) -> bool {
    let text = line_text(line).trim_ascii();
    !text.is_empty() && !text.starts_with(b"#")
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

/// Удаляет строку, в точности равную ключу. Без `allow_last` отказывается
/// убирать последний оставшийся ключ.
fn remove_key(file: &[u8], key: &str, allow_last: bool) -> KeyEdit {
    let mut updated = Vec::with_capacity(file.len());
    let mut removed = false;
    let mut keys_left = 0;
    for line in key_lines(file) {
        if line_text(line) == key.as_bytes() {
            removed = true;
            continue;
        }
        if is_key_line(line) {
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

/// Разбирает вывод `LIST_COMMAND` в список ключей. Строки, в которых не
/// найден тип ключа или сам ключ, пропускаются.
fn parse_key_list(text: &str) -> Vec<AuthorizedKey> {
    let mut keys = Vec::new();
    for record in text.lines().take(1_000) {
        let Some((fingerprint, line)) = record.split_once('\t') else {
            continue;
        };
        let fields = line.split_whitespace().collect::<Vec<_>>();
        // Перед типом ключа могут стоять параметры вроде `from="..."`.
        let key_index = fields.iter().position(|value| {
            value.starts_with("ssh-") || value.starts_with("ecdsa-") || value.starts_with("sk-")
        });
        let Some(index) = key_index else { continue };
        if fields.len() <= index + 1 {
            continue;
        }
        let mut hasher = DefaultHasher::new();
        line.hash(&mut hasher);
        keys.push(AuthorizedKey {
            id: format!("{:016x}", hasher.finish()),
            kind: fields[index].to_string(),
            fingerprint: fingerprint.to_string(),
            comment: fields.get(index + 2..).unwrap_or_default().join(" "),
            key: line.to_string(),
        });
    }
    keys
}

/// Список ключей из `~/.ssh/authorized_keys` подключённого пользователя.
/// Требует `ssh-keygen` на сервере.
pub fn authorized_keys(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<AuthorizedKey>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        Ok(parse_key_list(&client.exec_ok(LIST_COMMAND)?))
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
    action: &str,
    key: &str,
    confirm_last: bool,
    operation_id: Option<&str>,
) -> Result<KeyActionResult, String> {
    let key = key.trim();
    if !["add", "remove"].contains(&action)
        || key.is_empty()
        || key.contains(['\n', '\r', '\0'])
        || key.len() > 20_000
    {
        return Err("Invalid SSH key action".to_string());
    }
    if action == "add" && !(key.contains("ssh-") || key.contains("ecdsa-") || key.contains("sk-")) {
        return Err("Enter a valid OpenSSH public key".to_string());
    }
    with_client(store, server_id, operation_id, |client, _| {
        let cancellation = client.cancellation_token();
        let mut remote = SshRemote::new(client)?;
        edit_authorized_keys(
            &mut remote,
            cancellation.as_ref(),
            action,
            key,
            confirm_last,
        )
    })
}

/// Выполняет правку на уже открытом соединении. Если файла ещё нет, создаёт
/// `~/.ssh` с правами `700` и файл с правами `600`: иначе sshd откажется
/// принимать ключи.
fn edit_authorized_keys(
    remote: &mut SshRemote<'_>,
    cancellation: Option<&Arc<AtomicBool>>,
    action: &str,
    key: &str,
    confirm_last: bool,
) -> Result<KeyActionResult, String> {
    let ssh_directory = remote.home()?.join(".ssh");
    let path = ssh_directory.join("authorized_keys");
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
    let edit = match action {
        "add" => add_key(existing.as_deref().unwrap_or_default(), key),
        _ => remove_key(existing.as_deref().unwrap_or_default(), key, confirm_last),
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
    let outcome = replace_file(remote, &path, &expected, 0o600, &mut |writer| {
        writer
            .write_all(&updated)
            .map_err(|error| format!("Could not upload the key file: {error}"))?;
        Ok(Verify::Sha256(sum.clone()))
    })?;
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

    const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFirst alice@laptop";
    const RSA: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABSecond bob@desk";
    const NEW: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIThird carol@phone";

    /// Содержимое файла после правки; падает, если правка ничего не пишет.
    fn written(edit: KeyEdit) -> String {
        match edit {
            KeyEdit::Write(bytes) => String::from_utf8(bytes).unwrap(),
            other => panic!("expected a write, got {other:?}"),
        }
    }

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

    #[test]
    fn other_lines_are_kept_byte_for_byte() {
        let options = format!("from=\"10.0.0.0/8\",command=\"/usr/bin/backup  --all\" {RSA}");
        let file = format!("# team keys\n\n{options}\n   # indented comment\n{ED}\nк\n");
        let after_add = written(add_key(file.as_bytes(), NEW));
        assert_eq!(after_add, format!("{file}{NEW}\n"));
        let after_remove = written(remove_key(file.as_bytes(), ED, false));
        assert_eq!(
            after_remove,
            format!("# team keys\n\n{options}\n   # indented comment\nк\n")
        );

        // Байты не в UTF-8 в комментарии переживают обе правки.
        let mut raw = b"# \xEA\xEB\xFE\xF7\n".to_vec();
        raw.extend_from_slice(format!("{ED}\n{RSA}\n").as_bytes());
        let KeyEdit::Write(removed) = remove_key(&raw, ED, false) else {
            panic!("expected a write")
        };
        assert!(removed.starts_with(b"# \xEA\xEB\xFE\xF7\n"));
        let KeyEdit::Write(added) = add_key(&raw, NEW) else {
            panic!("expected a write")
        };
        assert!(added.starts_with(&raw));
    }

    #[test]
    fn removing_takes_only_the_exact_line() {
        let with_options = format!("no-pty {ED}");
        let file = format!("{ED}\n{with_options}\n{RSA}\n");
        assert_eq!(
            written(remove_key(file.as_bytes(), ED, false)),
            format!("{with_options}\n{RSA}\n")
        );
        assert_eq!(
            written(remove_key(file.as_bytes(), &with_options, false)),
            format!("{ED}\n{RSA}\n")
        );
        // Последнюю строку без перевода строки тоже можно удалить.
        let file = format!("{ED}\n{RSA}");
        assert_eq!(
            written(remove_key(file.as_bytes(), RSA, false)),
            format!("{ED}\n")
        );
    }

    #[test]
    fn a_key_that_is_gone_is_reported_and_nothing_is_written() {
        assert_eq!(
            remove_key(format!("{ED}\n").as_bytes(), RSA, false),
            KeyEdit::NotFound
        );
        assert_eq!(remove_key(b"", RSA, true), KeyEdit::NotFound);
    }

    #[test]
    fn the_last_key_needs_its_own_confirmation() {
        let file = format!("# only one\n\n{ED}\n");
        assert_eq!(remove_key(file.as_bytes(), ED, false), KeyEdit::LastKey);
        assert_eq!(
            written(remove_key(file.as_bytes(), ED, true)),
            "# only one\n\n"
        );
        // На сервере два ключа: удаление одного из них обычное.
        let file = format!("{ED}\n{RSA}\n");
        assert_eq!(
            written(remove_key(file.as_bytes(), ED, false)),
            format!("{RSA}\n")
        );
    }

    #[test]
    fn the_file_decides_what_the_last_key_is_not_the_list_on_screen() {
        // На экране ещё два ключа, но RSA уже удалён на сервере.
        let on_server = format!("{ED}\n");
        assert_eq!(
            remove_key(on_server.as_bytes(), ED, false),
            KeyEdit::LastKey
        );
        // Один и тот же ключ дважды остаётся одним ключом.
        let duplicated = format!("{ED}\n{ED}\n");
        assert_eq!(
            remove_key(duplicated.as_bytes(), ED, false),
            KeyEdit::LastKey
        );
    }

    #[test]
    fn the_key_list_reads_options_type_and_comment() {
        let text = format!(
            "SHA256:one\t{ED}\nSHA256:two\tfrom=\"10.0.0.1\" {RSA}\nno tab here\nSHA256:three\tnot a key line\n"
        );
        let keys = parse_key_list(&text);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].kind, "ssh-ed25519");
        assert_eq!(keys[0].fingerprint, "SHA256:one");
        assert_eq!(keys[0].comment, "alice@laptop");
        assert_eq!(keys[0].key, ED);
        assert_eq!(keys[1].kind, "ssh-rsa");
        assert_eq!(keys[1].comment, "bob@desk");
        // В действие удаления уходит вся строка вместе с параметрами.
        assert_eq!(keys[1].key, format!("from=\"10.0.0.1\" {RSA}"));
        assert_ne!(keys[0].id, keys[1].id);
    }
}

/// Сквозные тесты на настоящем sshd; как их запускать, описано в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::ssh::SshClient;

    const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFirst alice@laptop";
    const RSA: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABSecond bob@desk";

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
        let mut remote = SshRemote::new(client).unwrap();
        edit_authorized_keys(&mut remote, None, action, key, confirm_last).unwrap()
    }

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
