//! Прежние команды раздела: их зовёт только старый экран и уйдут они вместе с
//! ним (изменение `users-screen`, задача 3.4).
//!
//! Удаление записи и смена групп могут стереть чужие данные или лишить
//! администратора прав, поэтому их проверяют и выполняют скрипты
//! `scripts/account_delete.sh` и `scripts/account_groups.sh`. Они сверяют
//! состояние сервера с тем, что видел пользователь, и сообщают исход кодом
//! выхода (`docs/AUDIT.md`, пункт 1.8).
//!
//! Изменения идут от root и не отменяются: исход начатого действия виден
//! всегда.

mod change;
mod create;
mod delete;
mod read;

use crate::models::{
    AccountActionResult, AccountDeletePlan, AccountSnapshot, LinuxGroup, LinuxUser, ServerProfile,
    UserCreateInput,
};
use crate::ssh::{
    command_error, ensure_not_cancelled, quote_shell, with_client, ExecOutput, SshClient,
};
use crate::storage::Store;
use crate::sudo::{execute_privileged, execute_privileged_with_input, run_root_script};
use std::time::Duration;
use zeroize::Zeroizing;

pub use change::{action, reset_user_password, set_groups};
pub use create::create_user;
pub use delete::{delete_plan, delete_user};
pub use read::accounts;

/// Сколько ждать ответа скрипта. Стирание большого каталога идёт молча.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(900);

/// Пользователь, под которым открыто соединение.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ActiveUser {
    name: String,
    uid: u32,
    groups: Vec<String>,
}

/// Чем кончился запуск изменяющего скрипта.
enum Ran {
    /// Скрипт завершился сам; исход несёт код выхода.
    Finished(ExecOutput),
    /// Связь прервалась после запуска: что сделано, неизвестно.
    Lost(String),
}

/// Разбирает вывод `id -un; id -u; id -Gn`.
fn parse_active_user(text: &str) -> Option<ActiveUser> {
    let mut lines = text.lines();
    Some(ActiveUser {
        name: lines.next()?.trim().to_string(),
        uid: lines.next()?.trim().parse().ok()?,
        groups: lines
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_string)
            .collect(),
    })
}

/// Узнаёт у сервера, кто открыл соединение: имени из профиля мало, потому что
/// под одним UID может быть несколько имён.
fn active_user(client: &mut SshClient) -> Result<ActiveUser, String> {
    // `id -Gn` завершается с ошибкой, если группу сеанса уже удалили: сеанс
    // помнит её GID, а имени больше нет. Остальные имена она всё равно печатает.
    let output = client.exec_ok("id -un; id -u; id -Gn || true")?;
    parse_active_user(&output)
        .ok_or_else(|| "The server did not say which user this connection belongs to".to_string())
}

/// Запускает изменяющий скрипт от root.
///
/// Сначала проверяется, что root вообще доступен: ошибка на этом шаге значит,
/// что ничего не начато. После запуска скрипт не отменяется, его исход доходит
/// до пользователя даже после нажатой отмены, а ошибка связи возвращается как
/// `Ran::Lost`.
fn change(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    script: &str,
    arguments: &[&str],
) -> Result<Ran, String> {
    let ready = run_root_script(client, profile, store, "exit 0", &[], SCRIPT_TIMEOUT)?;
    if ready.exit_code != 0 {
        return Err(command_error(&ready));
    }
    ensure_not_cancelled(client.cancellation_token().as_ref())?;
    client.mark_committed();
    Ok(
        match run_root_script(client, profile, store, script, arguments, SCRIPT_TIMEOUT) {
            Ok(output) => Ran::Finished(output),
            Err(reason) => Ran::Lost(reason),
        },
    )
}

/// Отказывает в удалении и блокировке записи с UID 0 и пользователя
/// соединения, под каким бы именем они ни были записаны.
fn refuse_protected(name: &str, uid: u32, active: &ActiveUser) -> Result<(), String> {
    if uid == 0 {
        return Err(format!(
            "{name} has UID 0, the same as root, so it cannot be deleted or locked"
        ));
    }
    if name == active.name || uid == active.uid {
        return Err(format!(
            "{name} is the user of this SSH connection, so it cannot be deleted or locked"
        ));
    }
    Ok(())
}

/// Проверяет имя пользователя или группы. Имя не может начинаться с дефиса:
/// программа приняла бы его за параметр.
fn validate_account_name(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || value.starts_with('-')
        || !value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '+' | '.'))
    {
        return Err(format!("Invalid {label}"));
    }
    Ok(())
}

/// Общие данные модульных тестов.
#[cfg(test)]
mod testing {
    use super::*;

    /// `/etc/group` с группами обычных имён и одной испорченной строкой.
    pub(super) const GROUP: &str =
        "root:x:0:root\nsudo:x:27:alice,bob\ndocker:x:998:alice\nalice:x:1000:alice\nbroken\n";

    /// Список строк из литералов.
    pub(super) fn list(values: &[&str]) -> Vec<String> {
        values.iter().map(ToString::to_string).collect()
    }

    /// Пользователь соединения без прав root.
    pub(super) fn alice() -> ActiveUser {
        ActiveUser {
            name: "alice".to_string(),
            uid: 1000,
            groups: list(&["alice", "docker"]),
        }
    }

    /// Завершённый скрипт с таким кодом и выводом.
    pub(super) fn finished(exit_code: i32, stdout: &str, stderr: &str) -> Ran {
        Ran::Finished(ExecOutput {
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            exit_code,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::old::testing::alice;

    /// UID 0 защищён под любым именем, как и UID пользователя соединения.
    #[test]
    fn root_and_the_active_user_are_protected() {
        assert!(refuse_protected("toor", 0, &alice()).is_err());
        assert!(refuse_protected("alice", 1000, &alice()).is_err());
        assert!(refuse_protected("alias", 1000, &alice()).is_err());
        assert!(refuse_protected("bob", 1001, &alice()).is_ok());
    }

    /// Имя, похожее на параметр, и посторонние символы отклоняются.
    #[test]
    fn unusual_account_names_are_refused() {
        for name in ["", "-r", "a b", "a;b", "a,b", "a:b"] {
            assert!(validate_account_name(name, "username").is_err(), "{name:?}");
        }
        assert!(validate_account_name("www-data", "username").is_ok());
    }

    /// Ответ `id` разбирается построчно.
    #[test]
    fn the_active_user_is_parsed() {
        assert_eq!(
            parse_active_user("alice\n1000\nalice docker\n"),
            Some(alice())
        );
        assert_eq!(parse_active_user("alice\n"), None);
    }
}

/// Сквозные тесты через sudo на `sbx-alpine-fw`; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::change::{groups_outcome, GROUPS_SCRIPT};
    use super::delete::{delete_outcome, parse_delete_plan, DELETE_SCRIPT};
    use super::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::sudo::live_tests::{root_client, LiveAccount, ADDRESS, PASSWORD};

    /// Запускает скрипт так же, как приложение.
    fn run(live: &mut LiveAccount, script: &str, arguments: &[&str]) -> Ran {
        change(
            &mut live.client,
            &live.profile,
            &live.store,
            script,
            arguments,
        )
        .unwrap()
    }

    /// Через sudo без пароля и с паролем: группы меняются со сверкой, запись
    /// удаляется с каталогом и без него.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_accounts_are_changed_through_sudo() {
        let _turn = firewall_server_turn();
        let mut root = root_client();
        for user in ["fwadmin", "fwpass"] {
            let name = format!("acct-{user}");
            let home = format!("/home/{name}");
            sh(&mut root, &format!("deluser {name} 2>/dev/null; rm -rf {home}; adduser -D {name}; echo data > {home}/file"));
            let uid = sh(&mut root, &format!("id -u {name}"));
            let mut live = LiveAccount::connect(user, PASSWORD);
            assert_eq!(active_user(&mut live.client).unwrap().name, user);

            let ran = run(&mut live, GROUPS_SCRIPT, &[&name, "", "wheel,audio"]);
            assert_eq!(groups_outcome(ran), Ok(AccountActionResult::Done));
            // Без отметки нажатая отмена скрыла бы исход начатого изменения.
            assert!(live.client.take_committed());
            let ran = run(&mut live, GROUPS_SCRIPT, &[&name, "audio", ""]);
            assert_eq!(groups_outcome(ran), Ok(AccountActionResult::Changed));
            assert!(sh(&mut root, &format!("id -Gn {name}")).contains("wheel"));

            let plan = run(&mut live, DELETE_SCRIPT, &["plan", &name]);
            let Ran::Finished(plan) = plan else {
                panic!("the plan was lost")
            };
            let plan = parse_delete_plan(&name, &plan.stdout).unwrap();
            assert_eq!(
                (plan.uid.to_string(), plan.home.as_str()),
                (uid.clone(), home.as_str())
            );
            assert_eq!((plan.system, plan.home_kept_because), (false, None));

            let ran = run(
                &mut live,
                DELETE_SCRIPT,
                &["delete", &name, &uid, &home, "no"],
            );
            assert_eq!(delete_outcome(ran, &home), Ok(AccountActionResult::Done));
            assert_eq!(sh(&mut root, &format!("cat {home}/file")), "data");

            sh(
                &mut root,
                &format!("adduser -D -H {name}; chown -R {name} {home}"),
            );
            let uid = sh(&mut root, &format!("id -u {name}"));
            let ran = run(
                &mut live,
                DELETE_SCRIPT,
                &["delete", &name, &uid, &home, "yes"],
            );
            assert_eq!(delete_outcome(ran, &home), Ok(AccountActionResult::Done));
            assert_eq!(
                sh(
                    &mut root,
                    &format!("test -e {home} && echo there || echo gone")
                ),
                "gone"
            );
        }
    }

    /// Сеанс помнит GID удалённой группы, и `id -Gn` завершается с ошибкой;
    /// пользователь соединения всё равно определяется.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_active_user_is_known_after_their_group_is_deleted() {
        let _turn = firewall_server_turn();
        let mut root = root_client();
        sh(
            &mut root,
            "delgroup acct-gone 2>/dev/null; addgroup acct-gone; addgroup fwadmin acct-gone",
        );
        let mut client = SshClient::connect_for_tests(ADDRESS, "fwadmin", PASSWORD).unwrap();
        assert!(active_user(&mut client)
            .unwrap()
            .groups
            .contains(&"acct-gone".to_string()));
        sh(&mut root, "delgroup acct-gone");
        assert_ne!(client.exec("id -Gn").unwrap().exit_code, 0);
        assert_eq!(active_user(&mut client).unwrap().name, "fwadmin");
    }

    /// Скрипт, убитый сигналом, не выглядит успешным: его исход неизвестен.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_killed_script_has_an_unknown_outcome() {
        let _turn = firewall_server_turn();
        let mut live = LiveAccount::connect("fwadmin", PASSWORD);
        for script in ["kill -KILL $$", "kill -TERM $$"] {
            let error = live.client.exec(script).err().unwrap_or_default();
            assert!(error.contains("signal"), "{script}: {error:?}");
        }
    }
}
