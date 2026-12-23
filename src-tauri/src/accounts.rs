//! Учётные записи и группы Linux: список, создание, удаление и изменение.
//!
//! Удаление записи и смена групп могут стереть чужие данные или лишить
//! администратора прав, поэтому их проверяют и выполняют скрипты
//! `scripts/account_delete.sh` и `scripts/account_groups.sh`. Они сверяют
//! состояние сервера с тем, что видел пользователь, и сообщают исход кодом
//! выхода (`docs/AUDIT.md`, пункт 1.8).
//!
//! Изменения идут от root и не отменяются: исход начатого действия виден
//! всегда.

use crate::models::{
    AccountActionResult, AccountDeletePlan, AccountSnapshot, LinuxGroup, LinuxUser, ServerProfile,
    UserCreateInput,
};
use crate::ssh::{
    command_error, ensure_not_cancelled, execute_privileged, execute_privileged_with_input,
    quote_shell, run_root_script, with_client, ExecOutput, SshClient,
};
use crate::storage::Store;
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use zeroize::Zeroizing;

/// Скрипт плана и удаления записи; тот же файл проверяют сценарии в
/// `scripts/accounts/`.
const DELETE_SCRIPT: &str = include_str!("scripts/account_delete.sh");
/// Скрипт смены дополнительных групп.
const GROUPS_SCRIPT: &str = include_str!("scripts/account_groups.sh");
/// Сколько ждать ответа скрипта. Стирание большого каталога идёт молча.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(900);
/// Группы, членство в которых обычно даёт права администратора.
const ADMIN_GROUPS: [&str; 3] = ["sudo", "wheel", "admin"];
/// Границы UID обычных пользователей, если сервер их не называет.
const DEFAULT_UID_RANGE: (u32, u32) = (1000, 60000);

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

/// Читает `UID_MIN` и `UID_MAX` из текста `/etc/login.defs`.
fn uid_range(login_defs: &str) -> (u32, u32) {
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
fn parse_lastlog(text: &str) -> HashMap<String, String> {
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
fn parse_locked(shadow: &str) -> HashSet<String> {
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
fn parse_groups(text: &str) -> Vec<LinuxGroup> {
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
fn parse_users(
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
fn read_groups(client: &mut SshClient) -> Result<String, String> {
    client.exec_ok("if command -v getent >/dev/null 2>&1; then getent group; elif [ -r /etc/group ]; then cat /etc/group; else echo 'Neither getent nor a readable /etc/group is available' >&2; exit 69; fi")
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

/// Переводит исход скрипта, у которого есть только успех и отказ.
fn plain_outcome(ran: Ran) -> Result<AccountActionResult, String> {
    match ran {
        Ran::Finished(output) if output.exit_code == 0 => Ok(AccountActionResult::Done),
        Ran::Finished(output) => Err(command_error(&output)),
        Ran::Lost(reason) => Ok(AccountActionResult::Unknown { reason }),
    }
}

/// Разбирает план удаления, который напечатал скрипт.
fn parse_delete_plan(name: &str, text: &str) -> Option<AccountDeletePlan> {
    let field = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
    };
    let erase = field("erase")?;
    Some(AccountDeletePlan {
        name: name.to_string(),
        uid: field("uid")?.parse().ok()?,
        home: field("home")?.to_string(),
        system: field("system")? == "yes",
        home_kept_because: if erase == "yes" {
            None
        } else {
            Some(erase.strip_prefix("no ")?.to_string())
        },
    })
}

/// Строит план удаления записи: что показать в вопросе. Ничего не меняет, но
/// требует root: без него не видно чужих каталогов.
pub fn delete_plan(
    store: &Store,
    server_id: &str,
    name: &str,
    operation_id: Option<&str>,
) -> Result<AccountDeletePlan, String> {
    validate_account_name(name, "username")?;
    with_client(store, server_id, operation_id, |client, profile| {
        let output = run_root_script(
            client,
            profile,
            store,
            DELETE_SCRIPT,
            &["plan", name],
            SCRIPT_TIMEOUT,
        )?;
        if output.exit_code != 0 {
            return Err(command_error(&output));
        }
        parse_delete_plan(name, &output.stdout)
            .ok_or_else(|| "The server did not describe the account".to_string())
    })
}

/// Переводит исход удаления записи.
fn delete_outcome(ran: Ran, home: &str) -> Result<AccountActionResult, String> {
    match ran {
        Ran::Finished(output) => match output.exit_code {
            0 => Ok(AccountActionResult::Done),
            10 | 11 => Ok(AccountActionResult::Changed),
            13 => Ok(AccountActionResult::HomeKept {
                path: home.to_string(),
                reason: command_error(&output),
            }),
            _ => Err(command_error(&output)),
        },
        Ran::Lost(reason) => Ok(AccountActionResult::Unknown { reason }),
    }
}

/// Удаляет учётную запись, которую описал план: `uid` и `home` должны
/// совпасть с теми, что на сервере. Домашний каталог стирается только с
/// `erase_home` и только если скрипт снова признал его безопасным.
pub fn delete_user(
    store: &Store,
    server_id: &str,
    plan: &AccountDeletePlan,
    erase_home: bool,
    operation_id: Option<&str>,
) -> Result<AccountActionResult, String> {
    validate_account_name(&plan.name, "username")?;
    with_client(store, server_id, operation_id, |client, profile| {
        refuse_protected(&plan.name, plan.uid, &active_user(client)?)?;
        let uid = plan.uid.to_string();
        let erase = if erase_home { "yes" } else { "no" };
        let arguments = ["delete", &plan.name, &uid, &plan.home, erase];
        let ran = change(client, profile, store, DELETE_SCRIPT, &arguments)?;
        delete_outcome(ran, &plan.home)
    })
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
    expected
        .iter()
        .filter(|group| ADMIN_GROUPS.contains(&group.as_str()) && !wanted.contains(group))
        .cloned()
        .collect()
}

/// Переводит исход смены групп.
fn groups_outcome(ran: Ran) -> Result<AccountActionResult, String> {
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
fn check_added_groups(expected: &[String], wanted: &[String]) -> Result<(), String> {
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
fn check_group_deletion(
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
fn action_command(action: &str, name: &str, value: Option<&str>) -> Result<String, String> {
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

/// Создаёт пользователя и, если задан, сразу ставит ему пароль. Пароль идёт
/// через stdin. Если пароль поставить не удалось, пользователь остаётся.
pub fn create_user(
    store: &Store,
    server_id: &str,
    input: &UserCreateInput,
    operation_id: Option<&str>,
) -> Result<(), String> {
    validate_account_name(&input.name, "username")?;
    for group in &input.groups {
        validate_account_name(group, "group")?;
    }
    let mut useradd = "useradd -m".to_string();
    let mut adduser = "adduser -D".to_string();
    if let Some(home) = input.home.as_deref().filter(|v| !v.trim().is_empty()) {
        useradd.push_str(&format!(" -d {}", quote_shell(home)));
        adduser.push_str(&format!(" -h {}", quote_shell(home)));
    }
    if let Some(shell) = input.shell.as_deref().filter(|v| !v.trim().is_empty()) {
        useradd.push_str(&format!(" -s {}", quote_shell(shell)));
        adduser.push_str(&format!(" -s {}", quote_shell(shell)));
    }
    if !input.groups.is_empty() {
        useradd.push_str(&format!(" -G {}", quote_shell(&input.groups.join(","))));
    }
    useradd.push_str(&format!(" {}", quote_shell(&input.name)));
    adduser.push_str(&format!(" {}", quote_shell(&input.name)));
    for group in &input.groups {
        adduser.push_str(&format!(
            " && addgroup {} {}",
            quote_shell(&input.name),
            quote_shell(group)
        ));
    }
    let command = format!(
        "if command -v useradd >/dev/null 2>&1; then {useradd}; elif [ -e /etc/alpine-release ] && command -v adduser >/dev/null 2>&1 && command -v addgroup >/dev/null 2>&1; then {adduser}; else echo 'User creation requires shadow-utils/useradd or Alpine BusyBox adduser/addgroup' >&2; exit 69; fi"
    );
    with_client(store, server_id, operation_id, |client, profile| {
        execute_privileged(client, profile, store, &command)?;
        if let Some(password) = input.password.as_deref().filter(|v| !v.is_empty()) {
            let password_input = Zeroizing::new(format!("{}:{}\n", input.name, password));
            execute_privileged_with_input(
                client,
                profile,
                store,
                "if command -v chpasswd >/dev/null 2>&1; then chpasswd; else echo 'Password changes require chpasswd, which is not installed on this server' >&2; exit 69; fi",
                password_input.as_bytes(),
            )?;
        }
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: &str =
        "root:x:0:root\nsudo:x:27:alice,bob\ndocker:x:998:alice\nalice:x:1000:alice\nbroken\n";

    /// Список строк из литералов.
    fn list(values: &[&str]) -> Vec<String> {
        values.iter().map(ToString::to_string).collect()
    }

    /// Пользователь соединения без прав root.
    fn alice() -> ActiveUser {
        ActiveUser {
            name: "alice".to_string(),
            uid: 1000,
            groups: list(&["alice", "docker"]),
        }
    }

    /// Завершённый скрипт с таким кодом и выводом.
    fn finished(exit_code: i32, stdout: &str, stderr: &str) -> Ran {
        Ran::Finished(ExecOutput {
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            exit_code,
        })
    }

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

    /// План читается целиком; каталог с пробелами не обрезается.
    #[test]
    fn a_delete_plan_is_parsed() {
        let plan = parse_delete_plan(
            "bob",
            "uid 1001\nhome /home/bob smith\nsystem no\nerase no it does not exist\n",
        )
        .unwrap();
        assert_eq!(
            (plan.uid, plan.home.as_str(), plan.system),
            (1001, "/home/bob smith", false)
        );
        assert_eq!(plan.home_kept_because.as_deref(), Some("it does not exist"));
        let plan = parse_delete_plan("bob", "uid 1\nhome \nsystem yes\nerase yes\n").unwrap();
        assert_eq!(
            (plan.home.as_str(), plan.system, plan.home_kept_because),
            ("", true, None)
        );
        assert!(parse_delete_plan("bob", "uid 1001\n").is_none());
    }

    /// UID 0 защищён под любым именем, как и UID пользователя соединения.
    #[test]
    fn root_and_the_active_user_are_protected() {
        assert!(refuse_protected("toor", 0, &alice()).is_err());
        assert!(refuse_protected("alice", 1000, &alice()).is_err());
        assert!(refuse_protected("alias", 1000, &alice()).is_err());
        assert!(refuse_protected("bob", 1001, &alice()).is_ok());
    }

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

    /// Каждый код выхода удаления даёт свой исход; обрыв связи — неизвестный.
    #[test]
    fn delete_outcomes_are_told_apart() {
        let outcome = |ran| delete_outcome(ran, "/home/bob");
        assert_eq!(outcome(finished(0, "", "")), Ok(AccountActionResult::Done));
        assert_eq!(
            outcome(finished(10, "", "x")),
            Ok(AccountActionResult::Changed)
        );
        assert_eq!(
            outcome(finished(11, "", "x")),
            Ok(AccountActionResult::Changed)
        );
        assert_eq!(
            outcome(finished(13, "", "busy")),
            Ok(AccountActionResult::HomeKept {
                path: "/home/bob".to_string(),
                reason: "busy".to_string()
            })
        );
        assert!(outcome(finished(12, "", "no")).is_err());
        assert!(outcome(finished(127, "", "sh: not found")).is_err());
        assert!(matches!(
            outcome(Ran::Lost("gone".to_string())),
            Ok(AccountActionResult::Unknown { .. })
        ));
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

    /// Имя, похожее на параметр, и посторонние символы отклоняются.
    #[test]
    fn unusual_account_names_are_refused() {
        for name in ["", "-r", "a b", "a;b", "a,b", "a:b"] {
            assert!(validate_account_name(name, "username").is_err(), "{name:?}");
        }
        assert!(validate_account_name("www-data", "username").is_ok());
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
    use super::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};

    const ADDRESS: &str = "127.0.0.1:2224";
    const PASSWORD: &str = "servmgrbox123";

    /// Соединение под пользователем с sudo и его профиль в хранилище.
    struct Live {
        client: SshClient,
        store: Store,
        profile: ServerProfile,
        dir: std::path::PathBuf,
    }

    impl Live {
        /// Входит под `user`. Пароль sudo кладётся в хранилище секретов.
        fn connect(user: &str) -> Self {
            let client = SshClient::connect_for_tests(ADDRESS, user, PASSWORD)
                .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up");
            let dir =
                std::env::temp_dir().join(format!("servmgrbox-test-{}", uuid::Uuid::new_v4()));
            let store = Store::open(&dir.join("servmgrbox.db"), &dir.join("vault.bin")).unwrap();
            store
                .unlock_credentials("master-password-for-tests")
                .unwrap();
            let draft = serde_json::from_value(serde_json::json!({
                "name": user, "host": "127.0.0.1", "username": user, "port": 2224,
                "sudoPassword": PASSWORD,
            }))
            .unwrap();
            let profile = store.save_server(&draft).unwrap();
            Self {
                client,
                store,
                profile,
                dir,
            }
        }

        /// Запускает скрипт так же, как приложение.
        fn change(&mut self, script: &str, arguments: &[&str]) -> Ran {
            change(
                &mut self.client,
                &self.profile,
                &self.store,
                script,
                arguments,
            )
            .unwrap()
        }
    }

    impl Drop for Live {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Через sudo без пароля и с паролем: группы меняются со сверкой, запись
    /// удаляется с каталогом и без него.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_accounts_are_changed_through_sudo() {
        let _turn = firewall_server_turn();
        let mut root = SshClient::connect_for_tests(ADDRESS, "root", PASSWORD)
            .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up");
        for user in ["fwadmin", "fwpass"] {
            let name = format!("acct-{user}");
            let home = format!("/home/{name}");
            sh(&mut root, &format!("deluser {name} 2>/dev/null; rm -rf {home}; adduser -D {name}; echo data > {home}/file"));
            let uid = sh(&mut root, &format!("id -u {name}"));
            let mut live = Live::connect(user);
            assert_eq!(active_user(&mut live.client).unwrap().name, user);

            let ran = live.change(GROUPS_SCRIPT, &[&name, "", "wheel,audio"]);
            assert_eq!(groups_outcome(ran), Ok(AccountActionResult::Done));
            // Без отметки нажатая отмена скрыла бы исход начатого изменения.
            assert!(live.client.take_committed());
            let ran = live.change(GROUPS_SCRIPT, &[&name, "audio", ""]);
            assert_eq!(groups_outcome(ran), Ok(AccountActionResult::Changed));
            assert!(sh(&mut root, &format!("id -Gn {name}")).contains("wheel"));

            let plan = live.change(DELETE_SCRIPT, &["plan", &name]);
            let Ran::Finished(plan) = plan else {
                panic!("the plan was lost")
            };
            let plan = parse_delete_plan(&name, &plan.stdout).unwrap();
            assert_eq!(
                (plan.uid.to_string(), plan.home.as_str()),
                (uid.clone(), home.as_str())
            );
            assert_eq!((plan.system, plan.home_kept_because), (false, None));

            let ran = live.change(DELETE_SCRIPT, &["delete", &name, &uid, &home, "no"]);
            assert_eq!(delete_outcome(ran, &home), Ok(AccountActionResult::Done));
            assert_eq!(sh(&mut root, &format!("cat {home}/file")), "data");

            sh(
                &mut root,
                &format!("adduser -D -H {name}; chown -R {name} {home}"),
            );
            let uid = sh(&mut root, &format!("id -u {name}"));
            let ran = live.change(DELETE_SCRIPT, &["delete", &name, &uid, &home, "yes"]);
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
        let mut root = SshClient::connect_for_tests(ADDRESS, "root", PASSWORD)
            .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up");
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
        let mut live = Live::connect("fwadmin");
        for script in ["kill -KILL $$", "kill -TERM $$"] {
            let error = live.client.exec(script).err().unwrap_or_default();
            assert!(error.contains("signal"), "{script}: {error:?}");
        }
    }
}
