//! План удаления записи и само удаление.

use super::change::refuse_protected;
use super::check_known_name;
use super::server::{unverified, Change, Server};
use super::SCRIPT_TIMEOUT;
use crate::account_failure::AccountFailure;
use crate::models::{AccountOutcome, AccountRemovalPlan, HomeObstacle};
use crate::ssh::{sanitize_remote_message, ExecOutput};
use crate::sudo::{root_gap, run_root_script};

/// Скрипт плана и удаления записи; тот же файл проверяют сценарии в
/// `scripts/accounts/`.
const DELETE_SCRIPT: &str = include_str!("../scripts/account_delete.sh");

/// Читает слово о каталоге и имя, если каталог общий.
fn parse_obstacle(text: &str) -> (HomeObstacle, Option<String>) {
    let (word, other) = text.split_once(' ').unwrap_or((text, ""));
    let obstacle = serde_json::from_value(serde_json::Value::from(word));
    (
        obstacle.unwrap_or(HomeObstacle::Failed),
        (!other.is_empty()).then(|| other.to_string()),
    )
}

/// Разбирает план удаления, который напечатал скрипт.
fn parse_plan(name: &str, text: &str) -> Option<AccountRemovalPlan> {
    let field = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
    };
    let (home_kept, home_shared_with) = match field("erase")? {
        "yes" => (None, None),
        kept => {
            let (obstacle, other) = parse_obstacle(kept.strip_prefix("no ")?);
            (Some(obstacle), other)
        }
    };
    Some(AccountRemovalPlan {
        name: name.to_string(),
        uid: field("uid")?.parse().ok()?,
        home: field("home")?.to_string(),
        home_kept,
        home_shared_with,
        crontab: field("crontab")? == "yes",
    })
}

/// Строит план удаления: что показать в вопросе. Ничего не меняет, но требует
/// root: без него не видно чужих каталогов.
pub(super) fn plan(server: &mut Server, name: &str) -> Result<AccountRemovalPlan, String> {
    check_known_name(name)?;
    if let Some(gap) = root_gap(server.client, server.profile, server.store)? {
        return Err(AccountFailure::from_gap(gap).into_error());
    }
    let output = run_root_script(
        server.client,
        server.profile,
        server.store,
        DELETE_SCRIPT,
        &["plan", name],
        SCRIPT_TIMEOUT,
    )?;
    if output.exit_code != 0 {
        return Err(AccountFailure::from_script(&output, name).into_error());
    }
    parse_plan(name, &output.stdout)
        .ok_or_else(|| "The server did not describe the account".to_string())
}

/// Переводит ответ скрипта, который удалил запись.
fn removed(output: &ExecOutput, home: &str) -> AccountOutcome {
    if output.exit_code == 0 {
        return AccountOutcome::Done;
    }
    let kept = output
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("kept "));
    AccountOutcome::HomeKept {
        path: home.to_string(),
        reason: kept.map_or(HomeObstacle::Failed, |text| parse_obstacle(text).0),
        detail: sanitize_remote_message(output.stderr.trim()),
    }
}

/// Удаляет запись, которую описал план: `uid` и `home` должны совпасть с теми,
/// что на сервере. Каталог стирается только с `erase_home` и только если
/// скрипт снова признал его безопасным.
pub(super) fn remove(
    server: &mut Server,
    name: &str,
    uid: u32,
    home: &str,
    erase_home: bool,
) -> Result<AccountOutcome, String> {
    check_known_name(name)?;
    refuse_protected(name, uid, &server.active()?)?;
    let erase = if erase_home { "yes" } else { "no" };
    let uid = uid.to_string();
    server.begin()?;
    Ok(
        match server.change(DELETE_SCRIPT, &["delete", name, &uid, home, erase], name)? {
            Change::Made(output) => removed(&output, home),
            Change::Lost(reason) => unverified(&reason),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// План читается целиком; каталог с пробелами не обрезается, а у общего
    /// каталога назван второй хозяин.
    #[test]
    fn a_plan_is_parsed() {
        let plan = parse_plan(
            "bob",
            "uid 1001\nhome /home/bob smith\nsystem no\ncrontab yes\nerase no shared twin\n",
        )
        .unwrap();
        assert_eq!((plan.uid, plan.home.as_str()), (1001, "/home/bob smith"));
        assert_eq!(plan.home_kept, Some(HomeObstacle::Shared));
        assert_eq!(plan.home_shared_with.as_deref(), Some("twin"));
        assert!(plan.crontab);
        let plan = parse_plan("bob", "uid 1\nhome \nsystem yes\ncrontab no\nerase yes\n").unwrap();
        assert_eq!((plan.home.as_str(), plan.home_kept), ("", None));
        assert!(parse_plan("bob", "uid 1001\n").is_none());
    }

    /// Каждое слово о каталоге, которое печатает скрипт, приложению знакомо.
    #[test]
    fn every_word_about_the_home_folder_is_known() {
        for word in [
            "shallow",
            "link",
            "missing",
            "notFolder",
            "pathLink",
            "system",
            "notOwned",
            "mountsUnknown",
            "mounted",
            "shared",
        ] {
            assert!(DELETE_SCRIPT.contains(word), "{word}");
            assert_ne!(parse_obstacle(word).0, HomeObstacle::Failed, "{word}");
        }
    }

    /// Код 13 — запись удалена, а каталог остался; причина названа.
    #[test]
    fn a_kept_folder_is_not_a_success() {
        let output = |exit_code, stdout: &str, stderr: &str| ExecOutput {
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            exit_code,
        };
        assert_eq!(removed(&output(0, "", ""), "/h/b"), AccountOutcome::Done);
        assert_eq!(
            removed(&output(13, "kept failed\n", "busy\n"), "/h/b"),
            AccountOutcome::HomeKept {
                path: "/h/b".to_string(),
                reason: HomeObstacle::Failed,
                detail: "busy".to_string()
            }
        );
        assert!(matches!(
            removed(&output(13, "kept mounted\n", ""), "/h/b"),
            AccountOutcome::HomeKept {
                reason: HomeObstacle::Mounted,
                ..
            }
        ));
    }
}
