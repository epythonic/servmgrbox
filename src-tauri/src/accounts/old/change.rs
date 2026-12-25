//! Изменение записей и групп: состав групп, блокировка, оболочка, пароль.

use super::read::{parse_groups, read_groups};
use super::*;

/// Скрипт смены дополнительных групп.
pub(super) const GROUPS_SCRIPT: &str = include_str!("../../scripts/account_groups.sh");
/// Группы, членство в которых обычно даёт права администратора.
const ADMIN_GROUPS: [&str; 3] = ["sudo", "wheel", "admin"];
/// Границы UID обычных пользователей, если сервер их не называет.
/// Переводит исход скрипта, у которого есть только успех и отказ.
pub(super) fn plain_outcome(ran: Ran) -> Result<AccountActionResult, String> {
    match ran {
        Ran::Finished(output) if output.exit_code == 0 => Ok(AccountActionResult::Done),
        Ran::Finished(output) => Err(command_error(&output)),
        Ran::Lost(reason) => Ok(AccountActionResult::Unknown { reason }),
    }
}

/// Группы администраторов, которые `active` потерял бы, если `name` получит
/// список `wanted` вместо `expected`.
pub(super) fn admin_groups_lost(
    active: &ActiveUser,
    name: &str,
    expected: &[String],
    wanted: &[String],
) -> Vec<String> {
    if name != active.name || active.uid == 0 {
        return Vec::new();
    }
    expected
        .iter()
        .filter(|group| ADMIN_GROUPS.contains(&group.as_str()) && !wanted.contains(group))
        .cloned()
        .collect()
}

/// Переводит исход смены групп.
pub(super) fn groups_outcome(ran: Ran) -> Result<AccountActionResult, String> {
    match ran {
        Ran::Finished(output) => match output.exit_code {
            0 => Ok(AccountActionResult::Done),
            10 | 11 => Ok(AccountActionResult::Changed),
            13 => Ok(AccountActionResult::PartlyChanged {
                groups: output
                    .stdout
                    .trim()
                    .split(',')
                    .filter(|group| !group.is_empty())
                    .map(str::to_string)
                    .collect(),
                reason: output.stderr.trim().to_string(),
            }),
            _ => Err(command_error(&output)),
        },
        Ran::Lost(reason) => Ok(AccountActionResult::Unknown { reason }),
    }
}

/// Проверяет имена добавляемых групп. Имена, которые уже есть у пользователя,
/// приняты сервером и бывают необычными (`machines$`): отказ из-за них
/// заставил бы выйти из такой группы.
pub(super) fn check_added_groups(expected: &[String], wanted: &[String]) -> Result<(), String> {
    wanted
        .iter()
        .filter(|group| !expected.contains(group))
        .try_for_each(|group| validate_account_name(group, "group name"))
}

/// Заменяет дополнительные группы пользователя списком `wanted`, если на
/// сервере сейчас ровно `expected`.
///
/// Если пользователь соединения потерял бы группу администраторов, без
/// `confirm_admin_loss` ничего не меняется и возвращается
/// `AdminAccessAtRisk`.
pub fn set_groups(
    store: &Store,
    server_id: &str,
    name: &str,
    expected: &[String],
    wanted: &[String],
    confirm_admin_loss: bool,
    operation_id: Option<&str>,
) -> Result<AccountActionResult, String> {
    validate_account_name(name, "username")?;
    check_added_groups(expected, wanted)?;
    with_client(store, server_id, operation_id, |client, profile| {
        let lost = admin_groups_lost(&active_user(client)?, name, expected, wanted);
        if !lost.is_empty() && !confirm_admin_loss {
            return Ok(AccountActionResult::AdminAccessAtRisk { groups: lost });
        }
        let arguments = [name, &expected.join(","), &wanted.join(",")];
        groups_outcome(change(client, profile, store, GROUPS_SCRIPT, &arguments)?)
    })
}

/// Отказывает в удалении группы root и группы администраторов, в которой
/// состоит пользователь соединения. Членство проверяется и по базе групп, и
/// по сеансу: они расходятся, если группы менялись после входа.
pub(super) fn check_group_deletion(
    name: &str,
    groups: &[LinuxGroup],
    active: &ActiveUser,
) -> Result<(), String> {
    let Some(group) = groups.iter().find(|group| group.name == name) else {
        return Err(format!("There is no group named {name} on the server"));
    };
    if group.gid == 0 {
        return Err("The group with GID 0 cannot be deleted".to_string());
    }
    let is_member =
        active.groups.iter().any(|member| member == name) || group.members.contains(&active.name);
    if ADMIN_GROUPS.contains(&name) && is_member {
        return Err(format!(
            "The user of this SSH connection is in {name}. Deleting the group would take away administrator access."
        ));
    }
    Ok(())
}

/// Команда простого действия над записью или группой. Значения проходят через
/// `quote_shell`.
pub(super) fn action_command(
    action: &str,
    name: &str,
    value: Option<&str>,
) -> Result<String, String> {
    let name = quote_shell(name);
    Ok(match action {
        "lock" | "unlock" => {
            let (usermod_flag, passwd_flag) = if action == "lock" {
                ("-L", "-l")
            } else {
                ("-U", "-u")
            };
            format!("if command -v usermod >/dev/null 2>&1; then usermod {usermod_flag} {name}; elif command -v passwd >/dev/null 2>&1; then passwd {passwd_flag} {name}; else echo 'Account locking requires usermod or passwd' >&2; exit 69; fi")
        }
        "shell" => {
            let shell = quote_shell(
                value
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| "Enter a shell".to_string())?,
            );
            format!("if command -v usermod >/dev/null 2>&1; then usermod -s {shell} {name}; elif command -v chsh >/dev/null 2>&1; then chsh -s {shell} {name}; else echo 'Changing login shells requires usermod or chsh' >&2; exit 69; fi")
        }
        "create-group" => format!("if command -v groupadd >/dev/null 2>&1; then groupadd {name}; elif [ -e /etc/alpine-release ] && command -v addgroup >/dev/null 2>&1; then addgroup -S {name}; else echo 'Group creation requires groupadd or Alpine BusyBox addgroup' >&2; exit 69; fi"),
        "delete-group" => format!("if command -v groupdel >/dev/null 2>&1; then groupdel {name}; elif command -v delgroup >/dev/null 2>&1; then delgroup {name}; else echo 'Group deletion requires groupdel or delgroup' >&2; exit 69; fi"),
        _ => return Err("Unsupported account action".to_string()),
    })
}

/// Выполняет простое действие: `lock`, `unlock`, `shell`, `create-group`,
/// `delete-group`. Предусловия проверяются до запуска.
pub fn action(
    store: &Store,
    server_id: &str,
    action: &str,
    name: &str,
    value: Option<&str>,
    operation_id: Option<&str>,
) -> Result<AccountActionResult, String> {
    let label = if action.contains("group") {
        "group name"
    } else {
        "username"
    };
    validate_account_name(name, label)?;
    let command = format!(
        "PATH=$PATH:/usr/sbin:/sbin; {}",
        action_command(action, name, value)?
    );
    with_client(store, server_id, operation_id, |client, profile| {
        match action {
            "lock" => {
                let uid = client
                    .exec_ok(&format!("id -u {}", quote_shell(name)))?
                    .trim()
                    .parse()
                    .map_err(|_| format!("The server did not report the UID of {name}"))?;
                refuse_protected(name, uid, &active_user(client)?)?;
            }
            "delete-group" => {
                let groups = parse_groups(&read_groups(client)?);
                check_group_deletion(name, &groups, &active_user(client)?)?;
            }
            _ => {}
        }
        plain_outcome(change(client, profile, store, &command, &[])?)
    })
}

/// Ставит пользователю новый пароль; он идёт через stdin.
pub fn reset_user_password(
    store: &Store,
    server_id: &str,
    name: &str,
    password: &str,
    operation_id: Option<&str>,
) -> Result<(), String> {
    validate_account_name(name, "username")?;
    if password.is_empty() || password.contains('\n') {
        return Err("Enter a password".to_string());
    }
    let password_input = Zeroizing::new(format!("{name}:{password}\n"));
    with_client(store, server_id, operation_id, |client, profile| {
        execute_privileged_with_input(
            client,
            profile,
            store,
            "if command -v chpasswd >/dev/null 2>&1; then chpasswd; else echo 'Password changes require chpasswd, which is not installed on this server' >&2; exit 69; fi",
            password_input.as_bytes(),
        )
        .map(|_| ())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::old::testing::{alice, finished, list, GROUP};

    /// Вопрос о правах нужен, только когда пользователь соединения убирает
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

    /// Группу root и свою группу администраторов удалить нельзя, даже если
    /// сеанс о членстве ещё не знает.
    #[test]
    fn a_group_that_carries_admin_access_is_not_deleted() {
        let groups = parse_groups(GROUP);
        assert!(check_group_deletion("root", &groups, &alice()).is_err());
        assert!(check_group_deletion("sudo", &groups, &alice()).is_err());
        assert!(check_group_deletion("missing", &groups, &alice()).is_err());
        assert!(check_group_deletion("docker", &groups, &alice()).is_ok());
        let carol = ActiveUser {
            name: "carol".to_string(),
            uid: 1002,
            groups: vec![],
        };
        assert!(check_group_deletion("sudo", &groups, &carol).is_ok());
    }

    /// Частичная смена групп называет то, что получилось.
    #[test]
    fn a_partial_group_change_names_the_result() {
        assert_eq!(
            groups_outcome(finished(13, "docker,sudo\n", "failed\n")),
            Ok(AccountActionResult::PartlyChanged {
                groups: list(&["docker", "sudo"]),
                reason: "failed".to_string()
            })
        );
        assert_eq!(
            groups_outcome(finished(10, "", "")),
            Ok(AccountActionResult::Changed)
        );
        assert!(groups_outcome(finished(12, "", "no group")).is_err());
    }

    /// Группа с необычным именем, в которой пользователь уже состоит, не мешает
    /// менять остальные; добавить такую нельзя.
    #[test]
    fn only_added_group_names_are_checked() {
        let current = list(&["machines$", "domain users"]);
        let with = |name: &str| [current.clone(), list(&[name])].concat();
        assert!(check_added_groups(&current, &with("audio")).is_ok());
        assert!(check_added_groups(&current, &with("other$")).is_err());
        assert!(check_added_groups(&current, &with("-r")).is_err());
    }
}
