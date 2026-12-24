//! Раздел «SSH-ключи»: список ключей подключённого пользователя, добавление
//! и удаление.
//!
//! Файл `~/.ssh/authorized_keys` решает, кто может войти на сервер, поэтому
//! он читается по SFTP, разбирается и правится в памяти на уровне байтов и
//! заменяется целиком через `remote_write`: при любом сбое файл остаётся
//! прежним. Удаление последнего ключа требует отдельного согласия, и
//! «последний» определяется по файлу на сервере, а не по списку на экране.

mod edit;
mod line;
mod options;

use crate::models::{AuthorizedKey, KeyActionResult};
use crate::remote_write::{read_remote_bytes, Remote as _, SshRemote};
use crate::ssh::with_client;
use crate::storage::Store;
pub use edit::KeyAction;
use edit::{edit_authorized_keys, validate};
use line::{key_lines, line_id, line_text, parse_key_line};

/// Предел размера файла ключей. Тысячи ключей укладываются в него с запасом.
const AUTHORIZED_KEYS_LIMIT: usize = 1024 * 1024;

/// Сколько ключей показывается в списке.
const LISTED_KEYS_LIMIT: usize = 1_000;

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

#[cfg(test)]
mod tests {
    use super::line::tests::{EC, EC_PRINT, ED, ED_PRINT, RSA};
    use super::*;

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
}

/// Сквозные тесты на настоящем sshd; как их запускать, описано в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::line::tests::{EC, EC_PRINT, ED, ED_PRINT, RSA, RSA_PRINT};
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
