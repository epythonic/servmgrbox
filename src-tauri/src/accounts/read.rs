//! Чтение списка пользователей и групп (`scripts/account_list.sh`). Root не
//! нужен.

use super::server::parse_active_user;
use crate::accounts::{
    AccountGroup, AccountList, AccountProtection, AccountUser, LastLogin, ShellState,
};
use crate::script_output::{new_mark, sections};
use crate::ssh::Limits;
use crate::ssh::SshClient;
use crate::AppError;
use chrono::DateTime;
use std::collections::{HashMap, HashSet};

/// Скрипт списка; тот же файл проверяют сценарии в `scripts/accounts/`.
const LIST_SCRIPT: &str = include_str!("../scripts/account_list.sh");
/// Предел вывода: сетевых записей бывают тысячи.
const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;
/// Границы номеров обычных записей, если сервер их не называет.
const DEFAULT_RANGE: (u32, u32) = (1000, 60000);
/// Программы, которые вместо оболочки прощаются с пользователем.
const CLOSED_SHELLS: [&str; 6] = ["nologin", "false", "true", "sync", "shutdown", "halt"];

/// Не даёт ли эта оболочка войти.
pub(super) fn is_closed_shell(shell: &str) -> bool {
    CLOSED_SHELLS.contains(&shell.rsplit('/').next().unwrap_or(shell))
}

/// Границы номеров `kind` (`UID` или `GID`) из строк `/etc/login.defs`.
fn range(lines: &[&str], kind: &str) -> (u32, u32) {
    let value = |end: &str| {
        let key = format!("{kind}_{end}");
        lines
            .iter()
            .rev()
            .find_map(|line| line.strip_prefix(&key)?.trim().parse().ok())
    };
    (
        value("MIN").unwrap_or(DEFAULT_RANGE.0),
        value("MAX").unwrap_or(DEFAULT_RANGE.1),
    )
}

/// Разбирает вывод `lastlog` и `lastlog2`: имя, терминал, адрес, время. Время
/// занимает последние шесть слов; строка, где это не так, даёт «неизвестно».
fn parse_last_logins<'a>(lines: &[&'a str]) -> HashMap<&'a str, LastLogin> {
    lines
        .iter()
        .skip(1)
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?;
            if line.contains("**Never logged in**") {
                return Some((name, LastLogin::Absent));
            }
            let words = words.collect::<Vec<_>>();
            let known = words.len().checked_sub(6).and_then(|start| {
                let at = words[start..].join(" ");
                let at = DateTime::parse_from_str(&at, "%a %b %d %H:%M:%S %z %Y").ok()?;
                Some(LastLogin::Known {
                    at: at.to_rfc3339(),
                    // Первым из оставшихся слов идёт терминал.
                    from: words[..start].get(1).map(ToString::to_string),
                })
            });
            Some((name, known.unwrap_or(LastLogin::Unknown)))
        })
        .collect()
}

/// Группа до того, как к ней приписаны пользователи.
struct GroupLine<'a> {
    name: &'a str,
    gid: u32,
    members: Vec<String>,
}

/// Разбирает `/etc/group`. Строки не того вида пропускаются.
fn parse_groups<'a>(lines: &[&'a str]) -> Vec<GroupLine<'a>> {
    lines
        .iter()
        .filter_map(|line| {
            let mut fields = line.split(':');
            Some(GroupLine {
                name: fields.next()?,
                gid: fields.nth(1)?.parse().ok()?,
                members: fields
                    .next()?
                    .split(',')
                    .filter(|member| !member.is_empty())
                    .map(str::to_string)
                    .collect(),
            })
        })
        .collect()
}

/// Собирает список из ответа скрипта. `None`, если в нём нет пользователя
/// соединения: такой ответ оборван.
fn parse_list(output: &str, mark: &str) -> Option<AccountList> {
    let parts = sections(output, mark);
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let active = parse_active_user(lines("active").iter().copied())?;
    let local: HashSet<&str> = lines("local").iter().copied().collect();
    let missing: HashSet<&str> = lines("missing").iter().copied().collect();
    let last_logins = parts.get("logins").map(|lines| parse_last_logins(lines));
    let (uid_min, uid_max) = range(lines("limits"), "UID");
    let (gid_min, gid_max) = range(lines("limits"), "GID");
    let groups = parse_groups(lines("group"));

    let users = lines("passwd")
        .iter()
        .filter_map(|line| {
            let fields = line.split(':').collect::<Vec<_>>();
            let &[name, _, uid, gid, _, home, shell, ..] = fields.as_slice() else {
                return None;
            };
            let uid = uid.parse().ok()?;
            let gid = gid.parse().ok()?;
            Some(AccountUser {
                name: name.to_string(),
                uid,
                gid,
                home: home.to_string(),
                shell: shell.to_string(),
                shell_state: if is_closed_shell(shell) {
                    ShellState::NoLogin
                } else if missing.contains(shell) {
                    ShellState::Missing
                } else {
                    ShellState::Login
                },
                primary_group: groups
                    .iter()
                    .find(|group| group.gid == gid)
                    .map(|group| group.name.to_string()),
                supplementary_groups: groups
                    .iter()
                    .filter(|group| {
                        group.gid != gid && group.members.iter().any(|member| member == name)
                    })
                    .map(|group| group.name.to_string())
                    .collect(),
                last_login: match &last_logins {
                    Some(known) => known.get(name).cloned().unwrap_or(LastLogin::Absent),
                    None => LastLogin::Unknown,
                },
                system: uid < uid_min || uid > uid_max,
                local: local.contains(name),
                protection: if uid == 0 {
                    Some(AccountProtection::Root)
                } else if active.is(name, uid) {
                    Some(AccountProtection::Active)
                } else {
                    None
                },
            })
        })
        .collect::<Vec<_>>();
    let local_groups: HashSet<&str> = lines("localGroup").iter().copied().collect();
    let groups = groups
        .into_iter()
        .map(|group| AccountGroup {
            name: group.name.to_string(),
            gid: group.gid,
            primary_of: users
                .iter()
                .filter(|user| user.gid == group.gid)
                .map(|user| user.name.clone())
                .collect(),
            members: group.members,
            system: group.gid < gid_min || group.gid > gid_max,
            local: local_groups.contains(group.name),
        })
        .collect();
    Some(AccountList {
        users,
        groups,
        shells: lines("shells")
            .iter()
            .filter(|shell| !is_closed_shell(shell))
            .map(ToString::to_string)
            .collect(),
        active: active.name,
        can_change_shell: lines("tools").contains(&"shell"),
    })
}

/// Читает список. Ничего не меняет.
pub(super) fn read(client: &mut SshClient) -> Result<AccountList, AppError> {
    let mark = new_mark();
    let output = client.read_script(LIST_SCRIPT, &[&mark], Limits::of_output(OUTPUT_LIMIT))?;
    parse_list(&output, &mark).ok_or_else(|| "The server did not describe its accounts".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ скрипта с Debian: сетевая запись, системная, без оболочки.
    const LIST: &str = "banner\nM passwd\nroot:x:0:0:root:/root:/bin/bash\nwww-data:x:33:33::/var/www:/usr/sbin/nologin\nann:x:1000:1000:A:/home/ann:/bin/sh\nold:x:1001:100::/home/old:/no/such\nnet:x:5000:100::/home/net:\nshort:x\nM local\nroot\nwww-data\nann\nold\nM localGroup\nroot\nann\nusers\nsudo\nM group\nroot:x:0:\nann:x:1000:ann\nusers:x:100:\nsudo:x:27:ann,net\nbroken\nM limits\nUID_MIN 1000\nUID_MAX 60000\nM shells\n/bin/sh\n/usr/sbin/nologin\nM missing\n/no/such\nM active\nann\n1000\nann sudo\nM tools\nshell\n";

    /// Список собирается целиком: основная группа отдельно от остальных,
    /// защищённые, системные и сетевые записи отмечены.
    #[test]
    fn a_list_is_put_together() {
        let list = parse_list(LIST, "M").unwrap();
        let user = |name: &str| list.users.iter().find(|user| user.name == name).unwrap();
        assert_eq!(list.users.len(), 5);
        assert_eq!(list.active, "ann");
        assert_eq!(list.shells, ["/bin/sh"]);
        assert!(list.can_change_shell);
        assert_eq!(user("root").protection, Some(AccountProtection::Root));
        assert_eq!(user("ann").protection, Some(AccountProtection::Active));
        assert_eq!(user("old").protection, None);
        assert_eq!(user("ann").primary_group.as_deref(), Some("ann"));
        assert_eq!(user("ann").supplementary_groups, ["sudo"]);
        assert_eq!(user("www-data").shell_state, ShellState::NoLogin);
        assert!(user("www-data").system && user("www-data").primary_group.is_none());
        assert_eq!(user("old").shell_state, ShellState::Missing);
        // Пустая оболочка — это /bin/sh.
        assert_eq!(user("net").shell_state, ShellState::Login);
        assert!(!user("net").local && user("ann").local);
        // Журнала входов в ответе нет.
        assert_eq!(user("ann").last_login, LastLogin::Unknown);

        let users = list.groups.iter().find(|group| group.name == "users");
        let users = users.unwrap();
        assert_eq!(users.primary_of, ["old", "net"]);
        assert!(users.members.is_empty() && users.system && users.local);
        assert_eq!(
            parse_list("M passwd\nroot:x:0:0::/root:/bin/sh\n", "M"),
            None
        );
    }

    /// Последний вход: с адресом и без, никогда, непонятная строка,
    /// многобайтные знаки и отступ не роняют разбор.
    #[test]
    fn last_logins_are_told_apart() {
        let lines = [
            "Username         Port     From                                       Latest",
            "ann              ssh      127.0.0.1                                  Fri Dec 25 06:44:48 +0000 2026",
            "tty              tty1                                                Thu Dec  3 06:44:48 +0300 2026",
            "new                                        **Never logged in**",
            " a \u{a0}\u{1F600}x",
            "",
        ];
        let logins = parse_last_logins(&lines);
        assert_eq!(
            logins["ann"],
            LastLogin::Known {
                at: "2026-12-25T06:44:48+00:00".to_string(),
                from: Some("127.0.0.1".to_string())
            }
        );
        assert_eq!(
            logins["tty"],
            LastLogin::Known {
                at: "2026-12-03T06:44:48+03:00".to_string(),
                from: None
            }
        );
        assert_eq!(logins["new"], LastLogin::Absent);
        assert_eq!(logins["a"], LastLogin::Unknown);
        assert_eq!(logins.len(), 4);
    }

    /// Без `/etc/login.defs` действуют обычные границы.
    #[test]
    fn the_range_of_numbers_has_defaults() {
        assert_eq!(range(&[], "UID"), DEFAULT_RANGE);
        assert_eq!(range(&["UID_MIN 500", "GID_MIN 7"], "UID"), (500, 60000));
    }
}
