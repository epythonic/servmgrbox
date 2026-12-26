//! Изменение записей и групп: блокировка, пароль, оболочка, состав групп,
//! создание и удаление группы.

use super::own::{probe, settle};
use super::read::is_closed_shell;
use super::server::{unverified, ActiveUser, Change, Server};
use super::{check_known_name, check_new_name};
use crate::account_failure::{AccountFailure, AccountReason};
use crate::models::{AccountOutcome, LoginState};
use crate::ssh::{ensure_login_secrets, sanitize_remote_message};
use zeroize::Zeroizing;

/// Скрипт изменения одной записи или группы; тот же файл проверяют сценарии в
/// `scripts/accounts/`.
pub(super) const CHANGE_SCRIPT: &str = include_str!("../scripts/account_change.sh");
/// Скрипт смены дополнительных групп.
const GROUPS_SCRIPT: &str = include_str!("../scripts/account_groups.sh");
/// Группы, которые обычно дают права администратора: про них спрашивают до
/// изменения. Остальное решает проверка новым соединением.
const ADMIN_GROUPS: [&str; 3] = ["sudo", "wheel", "admin"];

/// Отказ с этой причиной.
fn refuse<T>(reason: AccountReason, target: &str) -> Result<T, String> {
    Err(AccountFailure::about(reason, target, "").into_error())
}

/// Отказывает в удалении и блокировке записи с UID 0 и пользователя
/// соединения, под каким бы именем они ни были записаны.
pub(super) fn refuse_protected(name: &str, uid: u32, active: &ActiveUser) -> Result<(), String> {
    if uid == 0 {
        return refuse(AccountReason::IsRoot, name);
    }
    if active.is(name, uid) {
        return refuse(AccountReason::IsActive, name);
    }
    Ok(())
}

/// Проверяет, что пароль можно передать через stdin одной строкой.
pub(super) fn check_password(password: &str) -> Result<(), String> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return refuse(AccountReason::BadPassword, "");
    }
    Ok(())
}

/// Какого состояния ждали от изменения входа и что получилось.
fn login_outcome(
    mode: &str,
    name: &str,
    found: Result<Option<LoginState>, String>,
) -> Result<AccountOutcome, String> {
    use LoginState::{Expired, KeyOnly, Locked, Open, Unknown};
    let state = match found {
        Ok(Some(state)) => state,
        Ok(None) => return refuse(AccountReason::NotApplied, name),
        Err(reason) => return Ok(unverified(&reason)),
    };
    Ok(match (mode, state) {
        ("lock", Locked | Expired) | ("unlock" | "password", Open) => AccountOutcome::Done,
        ("lock", KeyOnly | Unknown) => AccountOutcome::PasswordOnly,
        ("unlock", KeyOnly) => AccountOutcome::KeyOnly,
        // Поле с паролем за восклицательным знаком: PAM пустит по ключу.
        ("password", Locked | Expired | KeyOnly | Unknown) => AccountOutcome::StillClosed,
        _ => return refuse(AccountReason::NotApplied, name),
    })
}

/// Закрывает вход записи (`lock`) или возвращает его (`unlock`).
pub(super) fn set_lock(
    server: &mut Server,
    name: &str,
    uid: u32,
    lock: bool,
) -> Result<AccountOutcome, String> {
    check_known_name(name)?;
    if lock {
        refuse_protected(name, uid, &server.active()?)?;
    }
    let mode = if lock { "lock" } else { "unlock" };
    server.begin()?;
    match server.change(CHANGE_SCRIPT, &[mode, name, &uid.to_string()], name)? {
        Change::Lost(reason) => Ok(unverified(&reason)),
        Change::Made(_) => {
            let found = server.login_of(name);
            login_outcome(mode, name, found)
        }
    }
}

/// Ставит пароль. Скрипту он достаётся через stdin.
pub(super) fn send_password(
    server: &mut Server,
    name: &str,
    uid: u32,
    password: &str,
) -> Result<Change, String> {
    let line = Zeroizing::new(format!("{name}:{password}\n"));
    server.change_with_data(
        CHANGE_SCRIPT,
        &["password", name, &uid.to_string()],
        line.as_bytes(),
        name,
    )
}

/// Меняет пароль; блокировка остаётся. Пользователю соединения — только с
/// `accept_own`: сохранённый в приложении пароль перестанет подходить.
pub(super) fn set_password(
    server: &mut Server,
    name: &str,
    uid: u32,
    password: &str,
    accept_own: bool,
) -> Result<AccountOutcome, String> {
    check_known_name(name)?;
    check_password(password)?;
    let own = server.active()?.is(name, uid);
    if own && !accept_own {
        return Ok(AccountOutcome::OwnPassword);
    }
    server.begin()?;
    match send_password(server, name, uid, password)? {
        Change::Lost(reason) => Ok(unverified(&reason)),
        // Сохранённый пароль мог быть и паролем sudo: теперь он не подойдёт, и
        // состояние от root уже не прочитать. Что стало, сказал сам скрипт.
        Change::Made(output) if own => Ok(if output.stdout.trim() == "closed" {
            AccountOutcome::StillClosed
        } else {
            AccountOutcome::Done
        }),
        Change::Made(_) => {
            let found = server.login_of(name);
            login_outcome("password", name, found)
        }
    }
}

/// Меняет оболочку `expected` на `shell`. Пользователю соединения не ставится
/// оболочка, которая не даёт войти, а остальные проверяет новое соединение.
pub(super) fn set_shell(
    server: &mut Server,
    name: &str,
    uid: u32,
    expected: &str,
    shell: &str,
) -> Result<AccountOutcome, String> {
    check_known_name(name)?;
    if !shell.starts_with('/') || shell.contains([':', '\n']) {
        return refuse(AccountReason::BadShell, shell);
    }
    let own = server.active()?.is(name, uid);
    // Запись с UID 0 под другим именем — тоже путь к root, но не этот вход.
    if own && is_closed_shell(shell) {
        return refuse(AccountReason::OwnShell, shell);
    }
    let uid = uid.to_string();
    if own {
        ensure_login_secrets(server.profile, server.store)?;
    }
    server.begin()?;
    let change = |server: &mut Server, from: &str, to: &str| {
        server.change(CHANGE_SCRIPT, &["shell", name, &uid, from, to], name)
    };
    if let Change::Lost(reason) = change(server, expected, shell)? {
        return Ok(unverified(&reason));
    }
    if !own {
        return Ok(AccountOutcome::Done);
    }
    let probed = probe(server.profile, server.store);
    // От оболочки root не зависит: вопроса о нём здесь не бывает.
    let undone = settle(probed, true, Vec::new(), || {
        match change(server, shell, expected)? {
            Change::Made(_) => Ok(()),
            Change::Lost(reason) => Err(reason),
        }
    });
    Ok(undone.unwrap_or(AccountOutcome::Done))
}

/// Группы администраторов, которые `active` потерял бы, если `name` получит
/// список `wanted` вместо `expected`.
fn admin_groups_lost(
    active: &ActiveUser,
    name: &str,
    expected: &[String],
    wanted: &[String],
) -> Vec<String> {
    if name != active.name || active.uid == 0 {
        return Vec::new();
    }
    removed(expected, wanted)
        .into_iter()
        .filter(|group| ADMIN_GROUPS.contains(&group.as_str()))
        .collect()
}

/// Что есть в `before` и чего нет в `after`.
fn removed(before: &[String], after: &[String]) -> Vec<String> {
    before
        .iter()
        .filter(|group| !after.contains(group))
        .cloned()
        .collect()
}

/// Проверяет имена групп: в скрипт они идут через запятую. Необычные имена с
/// сервера (`machines$`, `domain users`) допустимы.
pub(super) fn check_group_names(groups: &[String]) -> Result<(), String> {
    groups.iter().try_for_each(|group| check_known_name(group))
}

/// Заменяет дополнительные группы списком `wanted`, если сейчас их ровно
/// `expected`.
///
/// Если после этого пользователь соединения теряет root, без `accept_loss`
/// прежний состав возвращается и ответом приходит `AdminAccessAtRisk`. Если
/// сервер перестал его пускать, прежний состав возвращается и с согласием.
pub(super) fn set_groups(
    server: &mut Server,
    name: &str,
    expected: &[String],
    wanted: &[String],
    accept_loss: bool,
) -> Result<AccountOutcome, String> {
    check_known_name(name)?;
    check_group_names(expected)?;
    check_group_names(wanted)?;
    let active = server.active()?;
    let lost = admin_groups_lost(&active, name, expected, wanted);
    if !lost.is_empty() && !accept_loss {
        return Ok(AccountOutcome::AdminAccessAtRisk { groups: lost });
    }
    if name == active.name {
        ensure_login_secrets(server.profile, server.store)?;
    }
    server.begin()?;
    let change = |server: &mut Server, from: &[String], to: &[String]| {
        server.change(GROUPS_SCRIPT, &[name, &from.join(","), &to.join(",")], name)
    };
    let output = match change(server, expected, wanted)? {
        Change::Lost(reason) => return Ok(unverified(&reason)),
        Change::Made(output) => output,
    };
    let (now, outcome) = if output.exit_code == 0 {
        (wanted.to_vec(), AccountOutcome::Done)
    } else {
        let groups = split_groups(&output.stdout);
        let detail = sanitize_remote_message(output.stderr.trim());
        (
            groups.clone(),
            AccountOutcome::PartlyChanged { groups, detail },
        )
    };
    if name != active.name {
        return Ok(outcome);
    }
    let probed = probe(server.profile, server.store);
    let undone = settle(
        probed,
        accept_loss,
        removed(expected, &now),
        || match change(server, &now, expected)? {
            Change::Made(output) if output.exit_code == 0 => Ok(()),
            Change::Made(output) => Err(output.stderr.trim().to_string()),
            Change::Lost(reason) => Err(reason),
        },
    );
    Ok(undone.unwrap_or(outcome))
}

/// Разбирает список групп через запятую.
fn split_groups(text: &str) -> Vec<String> {
    text.trim()
        .split(',')
        .filter(|group| !group.is_empty())
        .map(str::to_string)
        .collect()
}

/// Выполняет скрипт, у которого есть только успех и отказ.
fn run_plain(
    server: &mut Server,
    arguments: &[&str],
    name: &str,
) -> Result<AccountOutcome, String> {
    server.begin()?;
    Ok(match server.change(CHANGE_SCRIPT, arguments, name)? {
        Change::Made(_) => AccountOutcome::Done,
        Change::Lost(reason) => unverified(&reason),
    })
}

/// Создаёт обычную, не системную группу.
pub(super) fn create_group(server: &mut Server, name: &str) -> Result<AccountOutcome, String> {
    check_new_name(name)?;
    run_plain(server, &["create-group", name], name)
}

/// Отказывает в удалении группы, в которой состоит пользователь соединения: от
/// неё могут зависеть его вход (`AllowGroups`) и права sudo, а вернуть группу
/// было бы уже некому. Выйти из группы можно: это проверяет новое соединение.
fn check_group_deletion(name: &str, active: &ActiveUser) -> Result<(), String> {
    if active.groups.iter().any(|group| group == name) {
        return refuse(AccountReason::OwnGroup, name);
    }
    Ok(())
}

/// Удаляет группу. Группу root и основную группу хоть одного пользователя
/// отклоняет скрипт.
pub(super) fn delete_group(
    server: &mut Server,
    name: &str,
    gid: u32,
) -> Result<AccountOutcome, String> {
    check_known_name(name)?;
    check_group_deletion(name, &server.active()?)?;
    run_plain(server, &["delete-group", name, &gid.to_string()], name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::testing::{alice, list, reason_of};

    /// Исход называется по прочитанному состоянию, а не по коду программы.
    #[test]
    fn the_outcome_follows_the_state_read_again() {
        use LoginState::{Expired, KeyOnly, Locked, NoPassword, Open, Unknown};
        for (mode, state, wanted) in [
            ("lock", Locked, AccountOutcome::Done),
            ("lock", Expired, AccountOutcome::Done),
            ("lock", KeyOnly, AccountOutcome::PasswordOnly),
            ("lock", Unknown, AccountOutcome::PasswordOnly),
            ("unlock", Open, AccountOutcome::Done),
            ("unlock", KeyOnly, AccountOutcome::KeyOnly),
            ("password", Open, AccountOutcome::Done),
            ("password", Locked, AccountOutcome::StillClosed),
            ("password", Expired, AccountOutcome::StillClosed),
        ] {
            assert_eq!(login_outcome(mode, "bob", Ok(Some(state))), Ok(wanted));
        }
        for (mode, state) in [
            ("lock", Some(Open)),
            ("unlock", Some(Locked)),
            ("unlock", Some(NoPassword)),
            ("password", Some(NoPassword)),
            ("lock", None),
        ] {
            let refused = login_outcome(mode, "bob", Ok(state));
            assert_eq!(reason_of(refused), AccountReason::NotApplied, "{mode}");
        }
        assert!(matches!(
            login_outcome("lock", "bob", Err("gone".to_string())),
            Ok(AccountOutcome::Unverified { .. })
        ));
    }

    /// UID 0 защищён под любым именем, как и UID пользователя соединения.
    #[test]
    fn root_and_the_active_user_are_protected() {
        for (name, uid, reason) in [
            ("toor", 0, AccountReason::IsRoot),
            ("alice", 1000, AccountReason::IsActive),
            ("alias", 1000, AccountReason::IsActive),
        ] {
            assert_eq!(reason_of(refuse_protected(name, uid, &alice())), reason);
        }
        assert!(refuse_protected("bob", 1001, &alice()).is_ok());
    }

    /// Вопрос до изменения нужен, только когда пользователь соединения убирает
    /// группу администраторов у себя.
    #[test]
    fn losing_an_admin_group_is_noticed_only_for_the_active_user() {
        let before = list(&["sudo", "docker"]);
        assert_eq!(
            admin_groups_lost(&alice(), "alice", &before, &list(&["docker"])),
            ["sudo"]
        );
        assert!(admin_groups_lost(&alice(), "alice", &before, &list(&["sudo"])).is_empty());
        assert!(admin_groups_lost(&alice(), "bob", &before, &[]).is_empty());
        let root = ActiveUser {
            name: "root".to_string(),
            uid: 0,
            groups: vec![],
        };
        assert!(admin_groups_lost(&root, "root", &list(&["wheel"]), &[]).is_empty());
    }

    /// Свою группу удалить нельзя, как бы она ни называлась; чужую — можно.
    #[test]
    fn a_group_of_the_active_user_is_not_deleted() {
        let mut admin = alice();
        admin.groups = list(&["sudo", "ssh-users"]);
        for name in ["sudo", "ssh-users"] {
            assert_eq!(
                reason_of(check_group_deletion(name, &admin)),
                AccountReason::OwnGroup
            );
        }
        assert!(check_group_deletion("wheel", &admin).is_ok());
    }

    /// Необычные имена с сервера проходят, разделители списка — нет.
    #[test]
    fn group_names_from_the_server_are_accepted() {
        assert!(check_group_names(&list(&["machines$", "domain users"])).is_ok());
        for name in ["a,b", "a:b", "-r", "", "a\nb"] {
            assert!(check_group_names(&list(&[name])).is_err(), "{name:?}");
        }
    }

    /// Пароль с переводом строки изменил бы пароль и другой записи.
    #[test]
    fn a_password_is_one_line() {
        assert!(check_password("p:a ss'").is_ok());
        for password in ["", "a\nroot:x", "a\r"] {
            assert_eq!(
                reason_of(check_password(password)),
                AccountReason::BadPassword
            );
        }
    }
}
