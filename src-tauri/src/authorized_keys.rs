//! Раздел «SSH-ключи»: список ключей подключённого пользователя с ответом,
//! пустит ли каждый, добавление и удаление.
//!
//! Файл `~/.ssh/authorized_keys` решает, кто может войти на сервер, поэтому
//! он читается по SFTP, разбирается и правится в памяти на уровне байтов и
//! заменяется целиком через `remote_write`: при любом сбое файл остаётся
//! прежним. Удаление, после которого можно не войти, требует отдельного
//! согласия, и опасность определяется по файлу на сервере, а не по списку на
//! экране.
//!
//! Ключи списка никогда не проверяются пробным входом: новые OpenSSH на время
//! отбрасывают адрес, с которого были неудачные попытки. Один вход делает только
//! переход на ключ (`key_login.rs`) — сразу после записи и по просьбе пользователя.

mod access;
mod edit;
mod line;
mod models;
mod options;
mod own_key;
mod prospect;
mod verdict;

pub(crate) use self::models::*;
pub(crate) use self::prospect::{foresee, Hindrance};
use crate::key_failure::{KeyFailure, KeyReason};
use crate::remote_write::{read_remote_bytes, Remote as _, SshRemote};
use crate::server_call::ServerCall;
use crate::server_files::is_missing;
use crate::server_path::ServerPath;
use crate::ssh::{with_client, SshClient};
use crate::AppError;
use access::{read_access, read_settings, Access};
use line::{find_key, is_blank, key_lines, line_id, KeyLine};
use options::{parse_options, KeyOptions};
use own_key::{connection_key, ConnectionKey};
use ssh2::ErrorCode;
use std::collections::HashSet;

/// Предел размера файла ключей. Тысячи ключей укладываются в него с запасом.
const AUTHORIZED_KEYS_LIMIT: usize = 1024 * 1024;
/// Сколько раз убирать свою строку, пока файл меняет кто-то ещё.
const TAKE_BACK_ATTEMPTS: usize = 3;
/// Сколько ключей показывается в списке.
const LISTED_KEYS_LIMIT: usize = 1_000;

/// Всё, по чему судят о ключе: факты о сервере и настройки sshd.
struct Rules<'a> {
    access: &'a Access,
    settings: Option<&'a SshdSettings>,
}

/// Всё, что решено об одном ключе.
struct Judged {
    options: KeyOptions,
    verdict: KeyVerdict,
    /// На ключ можно рассчитывать: он пустит отсюда обычным входом.
    sure: bool,
}

impl Rules<'_> {
    /// Разбирает параметры ключа и решает, что sshd с ним сделает.
    fn judge(&self, key: &KeyLine) -> Judged {
        let options = parse_options(key.options.as_bytes());
        let verdict = verdict::key_verdict(
            key,
            &options,
            self.access.server,
            self.access.clock.as_ref(),
            self.settings,
        );
        let sure = verdict::surely_lets_in(
            key,
            &options,
            &verdict,
            self.access.server,
            self.access.client(),
        );
        Judged {
            options,
            verdict,
            sure,
        }
    }
}

/// Ограничения ключа для показа.
fn limits(options: &KeyOptions) -> KeyLimits {
    KeyLimits {
        from: options.from.clone(),
        command: options.command.clone(),
        expires: options
            .expires
            .iter()
            .min_by_key(|expiry| expiry.at)
            .map(|expiry| KeyExpiry {
                at: expiry.at.format("%Y-%m-%dT%H:%M:%S").to_string(),
                utc: expiry.utc,
            }),
        authority: options.authority,
        restricted: options.restricted,
    }
}

/// Список ключей из содержимого файла; `None` — файла ещё нет. Строки, которые
/// не являются ключами, сосчитаны и остальным не мешают.
fn describe(file: Option<&[u8]>, rules: &Rules<'_>, own: &ConnectionKey) -> KeyList {
    let mut keys = Vec::new();
    let mut seen = HashSet::new();
    let mut other_lines = 0;
    let mut hidden = 0;
    for line in key_lines(file.unwrap_or_default()) {
        let Ok(key) = find_key(line) else {
            other_lines += usize::from(!is_blank(line));
            continue;
        };
        let id = line_id(line);
        // Одинаковые строки удаляются вместе, поэтому и показаны одной.
        if !seen.insert(id.clone()) {
            continue;
        }
        if keys.len() == LISTED_KEYS_LIMIT {
            hidden += 1;
            continue;
        }
        let Judged {
            options,
            verdict,
            sure,
        } = rules.judge(&key);
        keys.push(AuthorizedKey {
            id,
            own: own.is(&key.blob),
            kind: key.kind,
            bits: key.bits,
            fingerprint: key.fingerprint,
            comment: key.comment,
            options: key.options,
            limits: limits(&options),
            unknown_options: options.unknown,
            verdict,
            sure,
        });
    }
    KeyList {
        keys,
        program: rules.access.server.program,
        obstacle: verdict::obstacle(rules.access.server, &rules.access.place, rules.settings),
        other_lines,
        hidden,
        missing: file.is_none(),
    }
}

/// Путь к каталогу `~/.ssh` и к файлу ключей в нём.
fn key_file(remote: &mut SshRemote<'_>) -> Result<(ServerPath, ServerPath), AppError> {
    let ssh_directory = remote.home()?.join(".ssh");
    let path = ssh_directory.join("authorized_keys");
    Ok((ssh_directory, path))
}

/// Читает файл ключей; `None`, если его ещё нет. Отказ сервера назван
/// причиной, а обрыв связи остаётся обычной ошибкой.
fn read_key_file(client: &mut SshClient) -> Result<Option<Vec<u8>>, AppError> {
    let cancellation = client.cancellation_token();
    let mut remote = SshRemote::new(client)?;
    let (_, path) = key_file(&mut remote)?;
    let shown = path.text().into_owned();
    let refused =
        |detail: &str| AppError::from(KeyFailure::at(KeyReason::Unreadable, shown.clone(), detail));
    let explain = |error: ssh2::Error| match error.code() {
        ErrorCode::SFTP(_) => refused(error.message()),
        ErrorCode::Session(_) => format!("Could not read {shown}: {error}").into(),
    };
    let stat = match remote.sftp().stat(&path) {
        Ok(stat) => stat,
        Err(error) if is_missing(error.code()) => {
            // Ссылка в никуда — не «файла нет»: создать его по ней нельзя.
            return if remote.is_link(&path)? {
                Err(refused("The link leads to a missing file"))
            } else {
                Ok(None)
            };
        }
        Err(error) => return Err(explain(error)),
    };
    if stat
        .size
        .is_some_and(|size| size > AUTHORIZED_KEYS_LIMIT as u64)
    {
        return Err(KeyFailure::at(KeyReason::TooLarge, shown.clone(), "").into());
    }
    // Отказ в открытии сообщает код, а общее чтение — только текст.
    remote.sftp().open(&path).map_err(explain)?;
    read_remote_bytes(remote.sftp(), &path, AUTHORIZED_KEYS_LIMIT, &cancellation)
        .map(Some)
        .map_err(|error| match error {
            AppError::Message { message } => refused(&message),
            decided => decided,
        })
}

/// Список ключей подключённого пользователя. Без `settings` о ключах сказано
/// только то, что от настроек sshd не зависит.
pub(crate) fn list(
    call: &ServerCall,
    settings: Option<&SshdSettings>,
) -> Result<KeyList, AppError> {
    with_client(call, |client, profile| {
        let access = read_access(client)?;
        let file = read_key_file(client)?;
        let rules = Rules {
            access: &access,
            settings,
        };
        Ok(describe(file.as_deref(), &rules, &connection_key(profile)))
    })
}

/// Настройки sshd, какими они действуют для подключённого пользователя.
pub(crate) fn settings(call: &ServerCall) -> Result<KeySettings, AppError> {
    with_client(call, |client, profile| {
        read_settings(client, profile, &call.store)
    })
}

/// Разбирает ключ, который пользователь ещё вводит. К серверу не обращается.
pub(crate) fn inspect(text: &str) -> Result<KeyPreview, AppError> {
    let (_, key) = edit::validate_key(text)?;
    let options = parse_options(key.options.as_bytes());
    Ok(KeyPreview {
        kind: key.kind,
        bits: key.bits,
        fingerprint: key.fingerprint,
        comment: key.comment,
        options: key.options,
        limits: limits(&options),
        unknown_options: options.unknown,
    })
}

/// Добавляет ключ в файл подключённого пользователя. Файл подменяется, только
/// если не изменился за время правки.
pub(crate) fn add(call: &ServerCall, key: &str) -> Result<KeyAddResult, AppError> {
    // Негодный ключ не стоит соединения, а закрытый не должен уйти дальше.
    edit::validate_key(key)?;
    with_client(call, |client, _| edit::add(client, key))
}

/// То же на уже открытом соединении.
pub(crate) fn add_over(client: &mut SshClient, key: &str) -> Result<KeyAddResult, AppError> {
    edit::add(client, key)
}

/// Убирает строку, которую только что записал `add_over`. Согласия не спрашивает:
/// возвращается прежнее, а вошло приложение не этим ключом. Нет такой строки —
/// убирать уже нечего.
pub(crate) fn take_back(client: &mut SshClient, id: &str) -> Result<(), AppError> {
    let accepted = [KeyRisk::Last, KeyRisk::Own];
    // Файл мог измениться между чтением и записью: тогда он читается ещё раз.
    for _ in 0..TAKE_BACK_ATTEMPTS {
        match edit::remove(client, id, &accepted, None, &ConnectionKey::None)? {
            KeyRemoveResult::Done | KeyRemoveResult::NotFound => return Ok(()),
            KeyRemoveResult::Changed | KeyRemoveResult::NeedsConsent { .. } => {}
        }
    }
    Err(KeyFailure::new(KeyReason::NotWritten).into())
}

/// Удаляет ключ. `accepted` — опасности, с которыми пользователь согласился;
/// если их больше, ничего не пишется, и ответ называет их все.
pub(crate) fn remove(
    call: &ServerCall,
    id: &str,
    accepted: &[KeyRisk],
    settings: Option<&SshdSettings>,
) -> Result<KeyRemoveResult, AppError> {
    with_client(call, |client, profile| {
        edit::remove(client, id, accepted, settings, &connection_key(profile))
    })
}

#[cfg(test)]
mod tests {
    use super::line::tests::{EC, EC_PRINT, ED, ED_PRINT, RSA};
    use super::verdict::parse_banner;
    use super::*;
    use crate::app_error::Refusal;
    use chrono::NaiveDate;

    /// Обычный сервер OpenSSH в полдень 24.12.2026, права на файл в порядке.
    pub(super) fn usual_access() -> Access {
        let noon = NaiveDate::from_ymd_opt(2026, 12, 24)
            .and_then(|day| day.and_hms_opt(12, 0, 0))
            .unwrap();
        Access::for_tests(parse_banner(Some("SSH-2.0-OpenSSH_10.6")), noon)
    }

    /// Список так, как его прочтёт команда на обычном сервере.
    fn described(file: Option<&[u8]>, own: &ConnectionKey) -> KeyList {
        let access = usual_access();
        let rules = Rules {
            access: &access,
            settings: None,
        };
        describe(file, &rules, own)
    }

    /// Ключи из содержимого файла.
    pub(super) fn list_keys(file: &[u8]) -> Vec<AuthorizedKey> {
        described(Some(file), &ConnectionKey::None).keys
    }

    /// Мусорные строки не мешают показать ключи и сосчитаны.
    #[test]
    fn junk_lines_do_not_hide_the_keys() {
        let file =
            format!("# team\n{ED}\nfrom=\"10.0.0.1\" {RSA}\nrandom text\n{EC}\n   \nssh-rsa AA\n");
        let list = described(Some(file.as_bytes()), &ConnectionKey::None);
        let keys = &list.keys;
        assert_eq!(keys.len(), 3);
        assert_eq!(keys[0].fingerprint, ED_PRINT);
        assert_eq!(keys[1].kind, "ssh-rsa");
        assert_eq!(keys[1].comment, "bob@desk");
        assert_eq!(keys[1].options, "from=\"10.0.0.1\"");
        assert_eq!(keys[1].limits.from.as_deref(), Some("10.0.0.1"));
        assert_eq!(keys[2].fingerprint, EC_PRINT);
        assert_ne!(keys[0].id, keys[1].id);
        assert_eq!((list.other_lines, list.hidden, list.missing), (2, 0, false));
        // Последняя строка без перевода строки тоже ключ.
        assert_eq!(list_keys(format!("{ED}\n{RSA}").as_bytes()).len(), 2);
        assert!(list_keys(b"").is_empty());
        assert!(described(None, &ConnectionKey::None).missing);
    }

    /// Одинаковые строки показаны одной, а разные строки с одним ключом —
    /// каждая, с общим отпечатком.
    #[test]
    fn identical_lines_are_shown_once() {
        let renamed = ED.replace("alice", "again");
        let keys = list_keys(format!("{ED}\n{ED}\r\n{renamed}\n").as_bytes());
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].fingerprint, keys[1].fingerprint);
        assert_ne!(keys[0].id, keys[1].id);
    }

    /// Ключ, которым вошло приложение, отмечен, а самый ранний срок показан.
    #[test]
    fn the_own_key_and_the_earliest_expiry_are_shown() {
        let own = ConnectionKey::Known(find_key(ED.as_bytes()).unwrap().blob);
        let file = format!("{ED}\nexpiry-time=\"20990101\",expiry-time=\"203001020304Z\" {RSA}\n");
        let list = described(Some(file.as_bytes()), &own);
        assert_eq!(list.keys[0].own, OwnKey::Yes);
        assert_eq!(list.keys[1].own, OwnKey::No);
        assert_eq!(
            list.keys[1].limits.expires,
            Some(KeyExpiry {
                at: "2030-01-02T03:04:00".to_string(),
                utc: true
            })
        );
    }

    /// Ключи сверх предела не показаны, но и не потеряны молча.
    #[test]
    fn keys_beyond_the_limit_are_counted() {
        let file = (0..LISTED_KEYS_LIMIT + 5)
            .map(|index| format!("{ED}{index}\n"))
            .collect::<String>();
        let list = described(Some(file.as_bytes()), &ConnectionKey::None);
        assert_eq!((list.keys.len(), list.hidden), (LISTED_KEYS_LIMIT, 5));
        assert_eq!(list.program, SshProgram::OpenSsh);
    }

    /// Введённый ключ разбирается до отправки тем же разбором.
    #[test]
    fn a_key_is_inspected_before_it_is_sent() {
        let preview = inspect(&format!(" command=\"x\" {RSA}\n")).unwrap();
        assert_eq!(
            (preview.kind.as_str(), preview.bits),
            ("ssh-rsa", Some(1024))
        );
        assert_eq!(preview.limits.command.as_deref(), Some("x"));
        let failure = KeyFailure::of(&inspect(&ED[..60]).unwrap_err())
            .cloned()
            .unwrap();
        assert_eq!(failure.reason, KeyReason::Truncated);
    }
}

/// Сквозные тесты на настоящем sshd; как их запускать, описано в
/// `remote_write::live_tests`.
#[cfg(test)]
pub(crate) mod live_tests {
    use super::line::tests::{EC, EC_PRINT, ED, ED_PRINT, NEW, RSA, RSA_PRINT};
    use super::*;
    use crate::app_error::Refusal;

    /// Два теста, одновременно создающие пользователей на одном сервере,
    /// могут получить один uid, поэтому они идут по очереди.
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Ждёт своей очереди; упавший тест очередь не занимает.
    pub(crate) fn turn() -> std::sync::MutexGuard<'static, ()> {
        ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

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

    /// Добавляет ключ от имени подключённого пользователя.
    fn add(client: &mut SshClient, key: &str) -> KeyAddResult {
        edit::add(client, key).unwrap()
    }

    /// Удаляет ключ, когда приложение вошло по паролю.
    fn remove(client: &mut SshClient, line: &str, accepted: &[KeyRisk]) -> KeyRemoveResult {
        let id = line_id(line.as_bytes());
        edit::remove(client, &id, accepted, None, &ConnectionKey::None).unwrap()
    }

    /// Читает список ключей так же, как это делает команда приложения.
    fn listed(client: &mut SshClient, settings: Option<&SshdSettings>) -> KeyList {
        let access = read_access(client).unwrap();
        let file = read_key_file(client).unwrap();
        let rules = Rules {
            access: &access,
            settings,
        };
        describe(file.as_deref(), &rules, &ConnectionKey::None)
    }

    /// Ответ «это последний ключ» при входе по паролю.
    const LAST: KeyRemoveResult = KeyRemoveResult::NeedsConsent {
        own: OwnKey::No,
        last: true,
        doubtful: false,
        password: None,
    };

    /// На сервере: список ключей совпадает с `ssh-keygen` и переживает мусорные строки.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_key_list_matches_ssh_keygen_and_survives_junk() {
        let _turn = turn();
        let (mut user, mut root) = fresh_user("keys3");
        let empty = listed(&mut user, None);
        assert!(empty.keys.is_empty() && empty.missing);
        assert_eq!(empty.program, SshProgram::OpenSsh);

        // Ключ с пробелом в конце строки, ключ с параметрами, комментарий в
        // CP1251 и мусор последней строкой без перевода строки.
        root.exec_ok(&format!(
            "mkdir -m 700 /home/keys3/.ssh && printf '%s \\n%s\\n%s \\352\\353\\n   \\nrandom text' '{ED}' 'from=\"10.0.0.1\" {RSA}' '{EC}' >/home/keys3/.ssh/authorized_keys && chown -R keys3 /home/keys3/.ssh && chmod 600 /home/keys3/.ssh/authorized_keys"
        ))
        .unwrap();
        let list = listed(&mut user, None);
        let keys = list.keys;
        assert_eq!(
            keys.iter()
                .map(|key| key.fingerprint.as_str())
                .collect::<Vec<_>>(),
            [ED_PRINT, RSA_PRINT, EC_PRINT]
        );
        assert!(keys.iter().all(|key| key.verdict == KeyVerdict::Works));
        assert_eq!((list.other_lines, list.obstacle), (1, None));

        // Те же отпечатки печатает ssh-keygen на сервере, если он там есть.
        root.exec_ok("command -v ssh-keygen >/dev/null || apk add --no-cache openssh-keygen >/dev/null 2>&1; true")
            .unwrap();
        let printed = root
            .exec_ok("head -n 3 /home/keys3/.ssh/authorized_keys | ssh-keygen -lf - | awk '{print $2}' | tr '\\n' ' '")
            .unwrap();
        assert_eq!(printed.trim(), format!("{ED_PRINT} {RSA_PRINT} {EC_PRINT}"));

        // Ключ с пробелом в конце удаляется сразу: рядом есть обычный ключ.
        let result = edit::remove(&mut user, &keys[0].id, &[], None, &ConnectionKey::None);
        assert_eq!(result.unwrap(), KeyRemoveResult::Done);
        // За ключом с комментарием не в UTF-8 останется только ключ для другого
        // адреса: на него рассчитывать нельзя, и нужно согласие.
        let result = edit::remove(&mut user, &keys[2].id, &[], None, &ConnectionKey::None);
        assert_eq!(
            result.unwrap(),
            KeyRemoveResult::NeedsConsent {
                own: OwnKey::No,
                last: true,
                doubtful: true,
                password: None,
            }
        );
        assert_eq!(listed(&mut user, None).keys.len(), 2);
        let agreed = [KeyRisk::Last];
        let result = edit::remove(&mut user, &keys[2].id, &agreed, None, &ConnectionKey::None);
        assert_eq!(result.unwrap(), KeyRemoveResult::Done);
        let left = listed(&mut user, None).keys;
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].fingerprint, RSA_PRINT);
        // Рядом остался посторонний текст, но ключ один: нужно согласие.
        let result = edit::remove(&mut user, &left[0].id, &[], None, &ConnectionKey::None);
        assert_eq!(result.unwrap(), LAST);
    }

    /// На сервере: первый ключ создаёт закрытые `.ssh` и `authorized_keys`.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_first_key_creates_a_private_directory_and_file() {
        let _turn = turn();
        let (mut user, mut root) = fresh_user("keys1");
        let id = line_id(ED.as_bytes());
        assert_eq!(remove(&mut user, ED, &[]), KeyRemoveResult::NotFound);
        assert_eq!(add(&mut user, ED), KeyAddResult::Done { id: id.clone() });
        let modes = root
            .exec_ok(
                "stat -c '%U:%a' /home/keys1/.ssh /home/keys1/.ssh/authorized_keys | tr '\\n' ' '",
            )
            .unwrap();
        assert_eq!(modes.trim(), "keys1:700 keys1:600");
        // Тот же ключ с другим комментарием второй раз не пишется.
        for line in [ED.to_string(), ED.replace("alice", "someone")] {
            assert_eq!(
                add(&mut user, &line),
                KeyAddResult::AlreadyPresent { id: id.clone() }
            );
        }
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
        let _turn = turn();
        let (mut user, mut root) = fresh_user("keys2");
        let mut file = || {
            root.exec_ok("cat /home/keys2/.ssh/authorized_keys")
                .unwrap()
        };
        // Файл написан вручную и не заканчивается переводом строки.
        user.exec_ok(&format!(
            "mkdir -m 700 ~/.ssh && printf '# mine\\n%s' '{ED}' >~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys"
        ))
        .unwrap();
        assert!(matches!(add(&mut user, RSA), KeyAddResult::Done { .. }));
        assert_eq!(file(), format!("# mine\n{ED}\n{RSA}\n"));
        assert_eq!(remove(&mut user, ED, &[]), KeyRemoveResult::Done);
        assert_eq!(remove(&mut user, ED, &[]), KeyRemoveResult::NotFound);
        // Остался один ключ: без отдельного согласия отказ, файл не тронут.
        assert_eq!(remove(&mut user, RSA, &[]), LAST);
        assert_eq!(file(), format!("# mine\n{RSA}\n"));

        // Просроченный ключ рядом с последним доступа не сохранит.
        let expired = format!("expiry-time=\"20200101\" {EC}");
        assert!(matches!(
            add(&mut user, &expired),
            KeyAddResult::Done { .. }
        ));
        assert_eq!(remove(&mut user, RSA, &[]), LAST);
        assert_eq!(
            remove(&mut user, RSA, &[KeyRisk::Last]),
            KeyRemoveResult::Done
        );
        assert_eq!(file(), format!("# mine\n{expired}\n"));

        // Ключ, которым вошло приложение, без согласия не удаляется.
        assert!(matches!(add(&mut user, NEW), KeyAddResult::Done { .. }));
        assert!(matches!(add(&mut user, RSA), KeyAddResult::Done { .. }));
        let own = ConnectionKey::Known(find_key(NEW.as_bytes()).unwrap().blob);
        let id = line_id(NEW.as_bytes());
        let before = file();
        assert_eq!(
            edit::remove(&mut user, &id, &[KeyRisk::Last], None, &own).unwrap(),
            KeyRemoveResult::NeedsConsent {
                own: OwnKey::Yes,
                last: false,
                doubtful: false,
                password: None
            }
        );
        assert_eq!(file(), before);
        assert_eq!(
            edit::remove(&mut user, &id, &[KeyRisk::Own], None, &own).unwrap(),
            KeyRemoveResult::Done
        );
        let state = user
            .exec_ok("stat -c '%U:%a' ~/.ssh/authorized_keys; ls -A ~/.ssh | wc -l")
            .unwrap();
        assert_eq!(
            state.split_whitespace().collect::<Vec<_>>(),
            ["keys2:600", "1"]
        );
    }

    /// На сервере: чужие права видны, а отказ в чтении и записи назван.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_obstacles_and_refusals_are_named() {
        let _turn = turn();
        let (mut user, mut root) = fresh_user("keys4");
        assert!(matches!(add(&mut user, ED), KeyAddResult::Done { .. }));
        user.exec_ok("chmod 770 ~/.ssh").unwrap();
        // Alpine не прощает и личной группы.
        assert_eq!(
            listed(&mut user, None).obstacle,
            Some(KeyObstacle::Writable {
                path: "/home/keys4/.ssh".to_string()
            })
        );
        let reason = |error: AppError| {
            let failure = KeyFailure::of(&error).unwrap_or_else(|| panic!("{error}"));
            (failure.reason, failure.target.clone())
        };
        let path = "/home/keys4/.ssh/authorized_keys".to_string();

        // Ни файл, ни его каталог пользователю писать нельзя.
        root.exec_ok("chown -R root /home/keys4/.ssh && chmod 755 /home/keys4/.ssh && chmod 644 /home/keys4/.ssh/authorized_keys")
            .unwrap();
        assert_eq!(
            reason(edit::add(&mut user, RSA).unwrap_err()),
            (KeyReason::ReadOnly, path.clone())
        );
        assert_eq!(listed(&mut user, None).keys.len(), 1);

        // Файл читает только root: это не «ключей нет».
        root.exec_ok("chmod 600 /home/keys4/.ssh/authorized_keys")
            .unwrap();
        assert_eq!(
            reason(read_key_file(&mut user).unwrap_err()),
            (KeyReason::Unreadable, path.clone())
        );
        // Файл больше предела не читается вовсе.
        root.exec_ok("chmod 644 /home/keys4/.ssh/authorized_keys && head -c 1100000 /dev/zero >/home/keys4/.ssh/authorized_keys")
            .unwrap();
        assert_eq!(
            reason(read_key_file(&mut user).unwrap_err()),
            (KeyReason::TooLarge, path)
        );
    }

    /// На сервере: настройки читает root с учётом блоков `Match`, а без него они
    /// остаются неизвестными.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_settings_of_sshd_are_read_for_the_user() {
        use crate::sudo::live_tests::{root_client, LiveAccount, PASSWORD};
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let mut root = root_client();
        let read = |user: &str, password: &str| {
            let mut account = LiveAccount::connect(user, password);
            read_settings(&mut account.client, &account.profile, &account.store).unwrap()
        };
        let KeySettings::Read { settings } = read("fwadmin", "") else {
            panic!("sudo without a password was not enough");
        };
        assert!(settings.pubkey && settings.strict_modes && settings.key_alone);
        assert_eq!(
            settings.password,
            Some(true),
            "the tests log in by password"
        );
        assert!(settings
            .key_files
            .contains(&".ssh/authorized_keys".to_string()));
        assert!(settings.algorithms.contains(&"ssh-ed25519".to_string()));

        // Блок для одного пользователя другого не касается.
        root.exec_ok("cp -p /etc/ssh/sshd_config /root/sshd_config.keys-test && printf '\\nMatch User fwpass\\n  PubkeyAuthentication no\\n  AuthenticationMethods password\\n' >>/etc/ssh/sshd_config")
            .unwrap();
        let matched = std::panic::catch_unwind(|| (read("fwpass", PASSWORD), read("fwadmin", "")));
        root.exec_ok("mv /root/sshd_config.keys-test /etc/ssh/sshd_config")
            .unwrap();
        let (fwpass, fwadmin) = matched.unwrap();
        let KeySettings::Read { settings } = fwpass else {
            panic!("sudo with a password was not enough");
        };
        assert!(!settings.pubkey && !settings.key_alone);
        assert_eq!(settings.password, Some(true));
        assert!(matches!(fwadmin, KeySettings::Read { settings } if settings.pubkey));

        // Без верного пароля sudo настройки не выдуманы.
        assert!(matches!(
            read("fwpass", "wrong"),
            KeySettings::Unknown {
                reason: SettingsGap::PasswordRejected,
                ..
            }
        ));
        assert!(matches!(
            read("fwpass", ""),
            KeySettings::Unknown {
                reason: SettingsGap::PasswordMissing,
                ..
            }
        ));
    }
}
