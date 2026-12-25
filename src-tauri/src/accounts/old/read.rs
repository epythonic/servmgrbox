//! Чтение пользователей и групп сервера и разбор прочитанного.

use super::*;
use std::collections::{HashMap, HashSet};

/// Границы UID обычных пользователей, если сервер их не называет.
const DEFAULT_UID_RANGE: (u32, u32) = (1000, 60000);

/// Читает `UID_MIN` и `UID_MAX` из текста `/etc/login.defs`.
pub(super) fn uid_range(login_defs: &str) -> (u32, u32) {
    let value = |key: &str| {
        login_defs.lines().rev().find_map(|line| {
            let mut fields = line.split_whitespace();
            (fields.next() == Some(key))
                .then(|| fields.next()?.parse().ok())
                .flatten()
        })
    };
    (
        value("UID_MIN").unwrap_or(DEFAULT_UID_RANGE.0),
        value("UID_MAX").unwrap_or(DEFAULT_UID_RANGE.1),
    )
}

/// Разбирает вывод `lastlog`: имя и последний вход. Кто не входил ни разу,
/// пропускается. Строка может начинаться с пробелов и содержать любые символы.
pub(super) fn parse_lastlog(text: &str) -> HashMap<String, String> {
    text.lines()
        .skip(1)
        .filter(|line| !line.contains("Never logged in"))
        .filter_map(|line| {
            let (name, rest) = line.trim_start().split_once(char::is_whitespace)?;
            let summary = rest
                .trim()
                .chars()
                .filter(|ch| !matches!(ch, '<' | '>' | '&' | '"' | '\''))
                .collect();
            Some((name.to_string(), summary))
        })
        .collect()
}

/// Имена записей, вход по паролю в которые закрыт.
pub(super) fn parse_locked(shadow: &str) -> HashSet<String> {
    shadow
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            let hash = fields.next()?;
            (hash.starts_with('!') || hash.starts_with('*')).then(|| name.to_string())
        })
        .collect()
}

/// Разбирает `/etc/group`. Строки не того вида пропускаются.
pub(super) fn parse_groups(text: &str) -> Vec<LinuxGroup> {
    text.lines()
        .filter_map(|line| {
            let fields = line.split(':').collect::<Vec<_>>();
            if fields.len() < 4 {
                return None;
            }
            Some(LinuxGroup {
                name: fields[0].to_string(),
                gid: fields[2].parse().ok()?,
                members: fields[3]
                    .split(',')
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .collect(),
            })
        })
        .collect()
}

/// Разбирает `/etc/passwd` и дополняет записи группами, последним входом и
/// признаками блокировки и системной записи.
pub(super) fn parse_users(
    passwd: &str,
    groups: &[LinuxGroup],
    last_logins: &HashMap<String, String>,
    locked: &HashSet<String>,
    (uid_min, uid_max): (u32, u32),
) -> Vec<LinuxUser> {
    passwd
        .lines()
        .filter_map(|line| {
            let fields = line.split(':').collect::<Vec<_>>();
            if fields.len() < 7 {
                return None;
            }
            let name = fields[0].to_string();
            let uid = fields[2].parse().ok()?;
            let gid = fields[3].parse().ok()?;
            let supplementary_groups = groups
                .iter()
                .filter(|group| group.gid != gid && group.members.contains(&name))
                .map(|group| group.name.clone())
                .collect::<Vec<_>>();
            let primary = groups.iter().find(|group| group.gid == gid);
            Some(LinuxUser {
                uid,
                gid,
                home: fields[5].to_string(),
                shell: fields[6].to_string(),
                groups: primary
                    .map(|group| group.name.clone())
                    .into_iter()
                    .chain(supplementary_groups.iter().cloned())
                    .collect(),
                supplementary_groups,
                last_login: last_logins.get(&name).cloned(),
                locked: locked.contains(&name),
                system: uid < uid_min || uid > uid_max,
                name,
            })
        })
        .collect()
}

/// Читает пользователей и группы сервера. Без прав на `/etc/shadow` признак
/// блокировки остаётся снятым.
pub fn accounts(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<AccountSnapshot, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        let passwd = client.exec_ok("if command -v getent >/dev/null 2>&1; then getent passwd; elif [ -r /etc/passwd ]; then cat /etc/passwd; else echo 'Neither getent nor a readable /etc/passwd is available' >&2; exit 69; fi")?;
        let groups = parse_groups(&read_groups(client)?);
        let lastlog = client.exec("LC_ALL=C lastlog 2>/dev/null || true")?.stdout;
        let login_defs = client
            .exec("cat /etc/login.defs 2>/dev/null || true")?
            .stdout;
        let shadow = execute_privileged(
            client,
            profile,
            store,
            "if command -v getent >/dev/null 2>&1; then getent shadow; elif [ -r /etc/shadow ]; then cat /etc/shadow; fi",
        )
        .unwrap_or_default();
        let users = parse_users(
            &passwd,
            &groups,
            &parse_lastlog(&lastlog),
            &parse_locked(&shadow),
            uid_range(&login_defs),
        );
        Ok(AccountSnapshot { users, groups })
    })
}

/// Текст базы групп сервера.
pub(super) fn read_groups(client: &mut SshClient) -> Result<String, String> {
    client.exec_ok("if command -v getent >/dev/null 2>&1; then getent group; elif [ -r /etc/group ]; then cat /etc/group; else echo 'Neither getent nor a readable /etc/group is available' >&2; exit 69; fi")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::old::testing::GROUP;

    /// Строка с отступом и многобайтным символом раньше роняла приложение:
    /// срез попадал внутрь символа.
    #[test]
    fn a_strange_lastlog_line_does_not_panic() {
        let text = "Username Port From Latest\n a \u{00a0}\u{1F600}x\nbob pts/0 <10.0.0.1> Mon\nnew **Never logged in**\n\nonly\n";
        let logins = parse_lastlog(text);
        assert_eq!(logins["bob"], "pts/0 10.0.0.1 Mon");
        assert_eq!(logins["a"], "\u{1F600}x");
        assert_eq!(logins.len(), 2);
    }

    /// Основная группа не попадает в дополнительные, даже если пользователь
    /// записан в ней участником.
    #[test]
    fn supplementary_groups_leave_out_the_primary_one() {
        let users = parse_users(
            "alice:x:1000:1000:A:/home/alice:/bin/sh\nwww-data:x:33:33::/var/www:/bin/false\nnobody:x:65534:0::/:/bin/false\nshort:x\n",
            &parse_groups(GROUP),
            &HashMap::new(),
            &parse_locked("alice:$6$x:1\nwww-data:*:1\n"),
            uid_range("# UID_MIN 5\nUID_MIN  1000\nUID_MAX 60000\n"),
        );
        assert_eq!(users.len(), 3);
        assert_eq!(users[0].supplementary_groups, ["sudo", "docker"]);
        assert_eq!(users[0].groups, ["alice", "sudo", "docker"]);
        assert_eq!((users[0].system, users[0].locked), (false, false));
        assert_eq!((users[1].system, users[1].locked), (true, true));
        assert!(users[2].system);
    }

    /// Без `/etc/login.defs` действуют обычные границы.
    #[test]
    fn the_uid_range_has_defaults() {
        assert_eq!(uid_range(""), DEFAULT_UID_RANGE);
        assert_eq!(uid_range("UID_MIN 500\n"), (500, 60000));
    }
}
