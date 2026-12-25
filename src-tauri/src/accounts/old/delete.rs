//! План удаления записи и само удаление.

use super::*;

/// Скрипт плана и удаления записи; тот же файл проверяют сценарии в
/// `scripts/accounts/`.
pub(super) const DELETE_SCRIPT: &str = include_str!("../../scripts/account_delete.sh");

/// Разбирает план удаления, который напечатал скрипт.
pub(super) fn parse_delete_plan(name: &str, text: &str) -> Option<AccountDeletePlan> {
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
pub(super) fn delete_outcome(ran: Ran, home: &str) -> Result<AccountActionResult, String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::old::testing::finished;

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
}
