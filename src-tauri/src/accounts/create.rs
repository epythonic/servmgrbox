//! Создание пользователя.

use super::change::{check_group_names, check_password, send_password};
use super::check_new_name;
use super::server::{unverified, Change, Server};
use crate::account_failure::{AccountFailure, AccountReason};
use crate::accounts::{AccountOutcome, NewAccount, NewAccountPart};
use crate::app_error::Refusal;
use crate::AppError;

/// Скрипт создания; тот же файл проверяют сценарии в `scripts/accounts/`.
const CREATE_SCRIPT: &str = include_str!("../scripts/account_create.sh");

/// Проверяет то, что видно без сервера: имя, каталог, оболочку и пароль.
/// Причина отказа говорит, о каком поле речь.
pub(super) fn check(input: &NewAccount) -> Result<(), AppError> {
    check_new_name(&input.name)?;
    let bad_path = |path: &str| {
        !path.is_empty()
            && (!path.starts_with('/')
                || path.ends_with('/')
                || path.contains([':', '\n'])
                || path
                    .split('/')
                    .skip(1)
                    .any(|part| matches!(part, "" | "." | "..")))
    };
    for (path, reason) in [
        (&input.home, AccountReason::BadHome),
        (&input.shell, AccountReason::BadShell),
    ] {
        if bad_path(path) {
            return Err(AccountFailure::about(reason, path.as_str(), "").into());
        }
    }
    check_group_names(&input.groups)?;
    input.password.as_deref().map_or(Ok(()), check_password)
}

/// Разбирает ответ скрипта: UID и чего не хватает.
fn parse_created(stdout: &str) -> Option<(u32, Vec<NewAccountPart>)> {
    let mut lines = stdout.lines();
    let uid = lines.next()?.trim().parse().ok()?;
    let missing = lines
        .filter_map(|line| match line.strip_prefix("missing ")? {
            "groups" => Some(NewAccountPart::Groups),
            "home" => Some(NewAccountPart::Home),
            "access" => Some(NewAccountPart::Access),
            _ => None,
        })
        .collect();
    Some((uid, missing))
}

/// Создаёт пользователя и, если задан, ставит ему пароль. Отказ значит, что
/// пользователя на сервере нет; всё, что не вышло после создания, называет
/// `CreatedPartly`.
pub(super) fn create(server: &mut Server, input: &NewAccount) -> Result<AccountOutcome, AppError> {
    check(input)?;
    let access = if input.password.is_some() {
        "password"
    } else {
        "key"
    };
    let groups = input.groups.join(",");
    let arguments = [&*input.name, &*input.home, &*input.shell, &*groups, access];
    server.begin()?;
    let output = match server.change(CREATE_SCRIPT, &arguments, &input.name)? {
        Change::Made(output) => output,
        Change::Lost(reason) => return Ok(unverified(&reason)),
    };
    let Some((uid, mut missing)) = parse_created(&output.stdout) else {
        return Ok(unverified(&"The server did not report the UID".into()));
    };
    let mut detail = output.stderr.trim().to_string();
    if let Some(password) = input.password.as_deref() {
        let refusal = match send_password(server, &input.name, uid, password) {
            Ok(Change::Made(_)) => None,
            Ok(Change::Lost(reason)) => Some(reason.to_string()),
            Err(error) => {
                Some(match AccountFailure::of(&error) {
                    // Без ответа программы остаётся назвать её саму.
                    Some(failure) if failure.detail.is_empty() => failure.target.clone(),
                    Some(failure) => failure.detail.clone(),
                    None => error.to_string(),
                })
            }
        };
        if let Some(refusal) = refusal {
            missing.push(NewAccountPart::Password);
            detail = [detail, refusal].join("\n").trim().to_string();
        }
    }
    Ok(if missing.is_empty() {
        AccountOutcome::Done
    } else {
        AccountOutcome::CreatedPartly { missing, detail }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::testing::{list, reason_of};

    /// Черновик, в котором всё в порядке.
    fn draft() -> NewAccount {
        NewAccount {
            name: "ann".to_string(),
            home: String::new(),
            shell: String::new(),
            groups: list(&["docker", "domain users"]),
            password: Some("Secret 1:x".to_string()),
        }
    }

    /// Каждая ошибка формы называет своё поле.
    #[test]
    fn a_mistake_names_its_field() {
        assert!(check(&draft()).is_ok());
        for home in ["home/ann", "/home/../etc", "/home/ann/", "/a//b", "/a:b"] {
            let mut input = draft();
            input.home = home.to_string();
            assert_eq!(reason_of(check(&input)), AccountReason::BadHome, "{home}");
        }
        let mut input = draft();
        input.shell = "bash".to_string();
        assert_eq!(reason_of(check(&input)), AccountReason::BadShell);
        let mut input = draft();
        input.password = Some(String::new());
        assert_eq!(reason_of(check(&input)), AccountReason::BadPassword);
        let mut input = draft();
        input.name = "1ann".to_string();
        assert_eq!(reason_of(check(&input)), AccountReason::BadName);
    }

    /// Ответ скрипта: UID и то, чего не хватает.
    #[test]
    fn what_is_missing_is_parsed() {
        assert_eq!(parse_created("1001\n"), Some((1001, vec![])));
        assert_eq!(
            parse_created("1001\nmissing groups\nmissing access\n"),
            Some((1001, vec![NewAccountPart::Groups, NewAccountPart::Access]))
        );
        assert_eq!(parse_created("refused"), None);
    }
}
