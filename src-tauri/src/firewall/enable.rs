//! Включение файрвола: план, скрипт с откатом по сроку и подтверждение
//! доступа новым SSH-соединением.

use super::host::Host;
use super::state::current;
use super::Provider;
use crate::firewall_failure::{FirewallFailure, FirewallReason};
use crate::models::{FirewallActionResult, FirewallEnablePlan, SshPortSource};
use std::time::Duration;

/// Скрипт включения с откатом; тот же файл проверяют сценарии в
/// `scripts/firewall/`.
pub(super) const ENABLE_SCRIPT: &str = include_str!("../scripts/firewall_change.sh");

/// Через сколько секунд сервер сам выключит файрвол, если приложение не
/// подтвердит доступ. Срок должен вмещать все попытки нового соединения.
pub(super) const ROLLBACK_SECONDS: u32 = 90;

/// Сколько раз приложение пробует открыть новое соединение после включения.
pub(super) const VERIFY_ATTEMPTS: u32 = 3;

/// Пауза между попытками нового соединения.
pub(super) const VERIFY_PAUSE: Duration = Duration::from_secs(3);

/// Порт, на который сервер принял соединение: четвёртое поле переменной
/// `SSH_CONNECTION` («адрес клиента, порт клиента, адрес сервера, порт
/// сервера»). Любой другой вид строки порта не даёт.
pub(super) fn ssh_port(ssh_connection: &str) -> Option<u16> {
    let fields: Vec<&str> = ssh_connection.split_whitespace().collect();
    let [_, _, _, port] = fields.as_slice() else {
        return None;
    };
    port.parse::<u16>().ok().filter(|port| *port != 0)
}

/// Проверяет, что путь из ответа скрипта похож на каталог отката. Вывод
/// сервера — недоверенные данные, а путь вернётся в команду от root.
pub(super) fn valid_rollback_dir(path: &str) -> bool {
    ["/run/servmgrbox-firewall-", "/tmp/servmgrbox-firewall-"]
        .iter()
        .filter_map(|prefix| path.strip_prefix(prefix))
        .any(|suffix| suffix.len() == 6 && suffix.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Порт текущего SSH-соединения на стороне сервера. Он может отличаться от
/// порта в профиле, если перед сервером стоит проброс. `printenv` выбран
/// потому, что работает одинаково в любой оболочке входа.
pub(super) fn current_ssh_port(host: &mut dyn Host) -> Result<(u16, SshPortSource), String> {
    let output = host.exec("printenv SSH_CONNECTION")?;
    Ok(match ssh_port(&output.stdout) {
        Some(port) => (port, SshPortSource::Connection),
        None => (host.profile_port(), SshPortSource::Profile),
    })
}

/// Строит план включения: порт SSH и правило, которого не хватает. На
/// сервере ничего не меняет.
pub(super) fn plan(host: &mut dyn Host) -> Result<(Provider, FirewallEnablePlan), String> {
    // Состояние читается тем же путём, что и для экрана: правило для порта
    // SSH в плане и в списке — одно и то же. Если его не прочитать,
    // включение не начинается: иначе пришлось бы добавлять правило вслепую.
    let firewall = current(host)?;
    let provider = firewall.provider;
    let ssh_port = firewall.ssh.port;
    // Считается правило, которое называет порт, даже если оно только для
    // некоторых адресов: расширять его приложение не станет.
    let rule_exists = firewall.rules.iter().any(|rule| rule.opens_ssh);
    Ok((
        provider,
        FirewallEnablePlan {
            provider,
            ssh_port,
            ssh_port_source: firewall.ssh.source,
            rule_exists,
            rule_to_add: (!rule_exists).then(|| provider.allow_ssh_text(ssh_port)),
            rollback_seconds: ROLLBACK_SECONDS,
        },
    ))
}

/// Включает файрвол и проверяет, что доступ по SSH сохранился.
pub(super) fn enable(
    host: &mut dyn Host,
    expected_ssh_port: Option<u16>,
) -> Result<FirewallActionResult, String> {
    // План строится заново: между показом и подтверждением правила и само
    // соединение могли измениться.
    let (provider, plan) = plan(host)?;
    if let Some(expected) = expected_ssh_port.filter(|expected| *expected != plan.ssh_port) {
        return Err(FirewallFailure::about(
            FirewallReason::SshPortChanged,
            plan.ssh_port.to_string(),
            &format!("the plan named port {expected}"),
        )
        .into_error());
    }
    let port = plan.ssh_port.to_string();
    let seconds = ROLLBACK_SECONDS.to_string();
    let add = if plan.rule_exists { "no" } else { "yes" };
    host.begin_commit();
    let output = match host.script(&["enable", provider.name(), &port, add, &seconds]) {
        Ok(output) => output,
        // Связь оборвалась, пока скрипт работал. Включился ли файрвол,
        // неизвестно; если включился, откат взведён.
        Err(error) => {
            return Ok(FirewallActionResult::Unverified {
                reason: error,
                rollback_seconds: ROLLBACK_SECONDS,
            });
        }
    };
    let answer = output.stdout.trim();
    match output.exit_code {
        0 if answer == "already" => Ok(FirewallActionResult::AlreadyEnabled),
        0 => match answer
            .strip_prefix("armed ")
            .filter(|dir| valid_rollback_dir(dir))
        {
            Some(dir) => Ok(verify(host, provider, dir, Undo::Enabling)),
            None => Ok(FirewallActionResult::Unverified {
                reason: "The server gave an unexpected answer after enabling the firewall"
                    .to_string(),
                rollback_seconds: ROLLBACK_SECONDS,
            }),
        },
        12 | 16 => {
            Err(FirewallFailure::about(FirewallReason::Rejected, "", &output.stderr).into_error())
        }
        // Так завершаются sudo и оболочка, когда скрипт не запустился; сам
        // скрипт этих кодов не возвращает.
        1 | 126 | 127 => {
            Err(FirewallFailure::about(FirewallReason::NotStarted, "", &output.stderr).into_error())
        }
        status => Ok(FirewallActionResult::Unverified {
            reason: format!("The enabling script stopped with status {status}"),
            rollback_seconds: ROLLBACK_SECONDS,
        }),
    }
}

/// Выключает файрвол сейчас и при загрузке. Доступ по SSH от этого не
/// страдает, поэтому отката нет; состояние перед командой читается, чтобы
/// знать, какой файрвол выключать.
pub(super) fn disable(host: &mut dyn Host) -> Result<FirewallActionResult, String> {
    let firewall = current(host)?;
    host.begin_commit();
    let output = host.run(firewall.provider.disable_command())?;
    if output.exit_code != 0 {
        return Err(FirewallFailure::about(
            FirewallReason::Rejected,
            "",
            &format!("{}\n{}", output.stderr, output.stdout),
        )
        .into_error());
    }
    Ok(FirewallActionResult::Done)
}

/// Что возвращается, когда доступ не подтверждён.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Undo {
    /// Включение: файрвол выключается.
    Enabling,
    /// Изменение правила: возвращаются прежние правила, файрвол остаётся
    /// включённым.
    Rule,
}

/// Подтверждает изменение по новому соединению; если оно не проходит,
/// отменяет изменение по прежнему.
pub(super) fn verify(
    host: &mut dyn Host,
    provider: Provider,
    dir: &str,
    undo: Undo,
) -> FirewallActionResult {
    let mut reason = String::new();
    for attempt in 0..VERIFY_ATTEMPTS {
        if attempt > 0 {
            host.pause(VERIFY_PAUSE);
        }
        match host.script_on_new_connection(&["confirm", dir]) {
            Ok(output) if output.exit_code == 0 && output.stdout.trim() == "confirmed" => {
                return FirewallActionResult::Done;
            }
            // Срок вышел раньше подтверждения: сервер уже выключил файрвол.
            Ok(output) if output.exit_code == 10 => {
                return FirewallActionResult::RolledBack {
                    reason: "Access could not be confirmed before the deadline".to_string(),
                };
            }
            // Соединение прошло, но скрипт ответил непонятно. Повтор ничего
            // не даст; файрвол выключается ниже.
            Ok(output) => {
                reason = format!(
                    "The confirmation stopped with status {}: {}",
                    output.exit_code,
                    output.stderr.trim()
                );
                break;
            }
            // Причина уходит в отчёт текстом, без пометки сбоя подключения.
            Err(error) => reason = crate::ssh::error_text(&error),
        }
    }
    let mut rollback = vec!["rollback", dir, provider.name()];
    if undo == Undo::Rule {
        rollback.push("rule");
    }
    match host.script(&rollback) {
        Ok(output) if output.exit_code == 0 && output.stdout.trim() == "rolled-back" => {
            FirewallActionResult::RolledBack { reason }
        }
        _ => FirewallActionResult::Unverified {
            reason,
            rollback_seconds: ROLLBACK_SECONDS,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firewall::host::testing::{output, refusal, Fake};
    use crate::models::FirewallGap;
    use crate::ssh::ExecOutput;

    const DIR: &str = "/run/servmgrbox-firewall-Ab12Cd";

    /// Ответ скрипта «включён, откат взведён».
    fn armed() -> Result<ExecOutput, String> {
        Ok(output(0, &format!("armed {DIR}\n"), ""))
    }

    /// Порт берётся из четвёртого поля `SSH_CONNECTION`, и только из строки
    /// правильного вида.
    #[test]
    fn the_ssh_port_is_the_server_side_of_the_connection() {
        assert_eq!(ssh_port("198.51.100.7 51000 192.0.2.10 2222\n"), Some(2222));
        assert_eq!(ssh_port("2001:db8::7 51000 2001:db8::10 22"), Some(22));
        assert_eq!(ssh_port(""), None);
        assert_eq!(ssh_port("198.51.100.7 51000 192.0.2.10"), None);
        assert_eq!(ssh_port("a b c d e"), None);
        assert_eq!(ssh_port("a b c 0"), None);
        assert_eq!(ssh_port("a b c 70000"), None);
        assert_eq!(ssh_port("a b c ssh"), None);
    }

    /// Каталог отката принимается только того вида, какой создаёт скрипт.
    #[test]
    fn only_a_rollback_directory_of_the_script_is_accepted() {
        assert!(valid_rollback_dir("/run/servmgrbox-firewall-Ab12Cd"));
        assert!(valid_rollback_dir("/tmp/servmgrbox-firewall-zzzzzz"));
        for bad in [
            "/etc",
            "/run/servmgrbox-firewall-",
            "/run/servmgrbox-firewall-Ab12C",
            "/run/servmgrbox-firewall-Ab12Cd/..",
            "/run/servmgrbox-firewall-Ab 2Cd",
            "/var/servmgrbox-firewall-Ab12Cd",
            "/run/servmgrbox-firewall-Ab12C;",
        ] {
            assert!(!valid_rollback_dir(bad), "{bad}");
        }
    }

    /// План называет порт соединения и правило, которого не хватает.
    #[test]
    fn the_plan_names_the_port_of_the_connection_and_the_missing_rule() {
        let mut host = Fake::ufw();
        let (provider, plan) = plan(&mut host).unwrap();
        assert_eq!(provider, Provider::Ufw);
        assert_eq!(plan.ssh_port, 2222);
        assert_eq!(plan.ssh_port_source, SshPortSource::Connection);
        assert!(!plan.rule_exists);
        assert_eq!(plan.rule_to_add.as_deref(), Some("ufw allow 2222/tcp"));
        assert!(host.calls_of("script").is_empty());
        assert!(!host.committed);
    }

    /// Существующее правило для порта в плане отмечено, новое не предлагается.
    #[test]
    fn the_plan_adds_nothing_when_a_rule_for_the_port_exists() {
        let mut host = Fake {
            show_added:
                "Added user rules:\nufw allow from 203.0.113.5 to any port 2222 proto tcp\n",
            ..Fake::ufw()
        };
        let (_, plan) = plan(&mut host).unwrap();
        assert!(plan.rule_exists);
        assert_eq!(plan.rule_to_add, None);
    }

    /// Если сервер не сообщил порт соединения, берётся порт из профиля, и
    /// план говорит, что это предположение.
    #[test]
    fn the_plan_falls_back_to_the_profile_port() {
        let mut host = Fake {
            ssh_connection: "",
            ..Fake::ufw()
        };
        let (_, plan) = plan(&mut host).unwrap();
        assert_eq!(plan.ssh_port, 22);
        assert_eq!(plan.ssh_port_source, SshPortSource::Profile);
    }

    /// Без файрвола плана нет.
    #[test]
    fn there_is_no_plan_without_a_firewall() {
        let mut host = Fake {
            provider: "",
            ..Fake::ufw()
        };
        assert_eq!(
            refusal(plan(&mut host)).reason,
            FirewallReason::NotInstalled
        );
        assert!(host.calls_of("state").is_empty());
    }

    /// Без прав root плана нет, и причина названа.
    #[test]
    fn there_is_no_plan_without_root() {
        let mut host = Fake {
            gap: Some((FirewallGap::PasswordMissing, String::new())),
            ..Fake::ufw()
        };
        assert_eq!(
            refusal(enable(&mut host, None)).reason,
            FirewallReason::PasswordMissing
        );
        assert!(host.calls_of("script").is_empty());
        assert!(!host.committed);
    }

    /// Включение: скрипт взводит откат, новое соединение его отменяет.
    #[test]
    fn enabling_is_done_once_a_new_connection_confirms_it() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
        let result = enable(&mut host, Some(2222)).unwrap();
        assert_eq!(result, FirewallActionResult::Done);
        assert_eq!(host.calls_of("script"), ["script enable ufw 2222 yes 90"]);
        assert_eq!(host.calls_of("fresh"), [format!("fresh confirm {DIR}")]);
        assert!(host.committed);
    }

    /// Существующее правило не расширяется: скрипту сказано ничего не добавлять.
    #[test]
    fn enabling_does_not_add_a_rule_next_to_an_existing_one() {
        let mut host = Fake {
            show_added: "Added user rules:\nufw limit 2222/tcp\n",
            ..Fake::ufw()
        };
        host.scripts.push_back(armed());
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
        enable(&mut host, None).unwrap();
        assert_eq!(host.calls_of("script"), ["script enable ufw 2222 no 90"]);
    }

    /// Файрвол, который уже включён, не трогается и не проверяется.
    #[test]
    fn a_firewall_that_is_already_on_needs_no_confirmation() {
        let mut host = Fake::ufw();
        host.scripts.push_back(Ok(output(0, "already\n", "")));
        assert_eq!(
            enable(&mut host, None).unwrap(),
            FirewallActionResult::AlreadyEnabled
        );
        assert!(host.calls_of("fresh").is_empty());
    }

    /// Порт соединения изменился после показа плана: включение не начинается.
    #[test]
    fn enabling_stops_when_the_ssh_port_is_not_the_one_in_the_plan() {
        let mut host = Fake::ufw();
        let failure = refusal(enable(&mut host, Some(22)));
        assert_eq!(
            (failure.reason, failure.target.as_str()),
            (FirewallReason::SshPortChanged, "2222")
        );
        assert!(host.calls_of("script").is_empty());
        assert!(!host.committed);
    }

    /// Новое соединение не проходит: после трёх попыток файрвол выключается
    /// по прежнему соединению, причина названа.
    #[test]
    fn enabling_is_rolled_back_when_no_new_connection_gets_through() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.scripts.push_back(Ok(output(0, "rolled-back\n", "")));
        let result = enable(&mut host, None).unwrap();
        assert_eq!(
            result,
            FirewallActionResult::RolledBack {
                reason: "connection refused".to_string()
            }
        );
        assert_eq!(host.calls_of("fresh").len(), 3);
        assert_eq!(host.calls_of("pause").len(), 2);
        assert_eq!(
            host.calls_of("script")[1],
            format!("script rollback {DIR} ufw")
        );
    }

    /// Вторая попытка соединения удалась: отката нет.
    #[test]
    fn a_later_attempt_can_still_confirm() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.fresh.push_back(Err("timed out".to_string()));
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
        assert_eq!(enable(&mut host, None).unwrap(), FirewallActionResult::Done);
        assert_eq!(host.calls_of("script").len(), 1);
    }

    /// Не работает ни новое, ни прежнее соединение: исход не подтверждён,
    /// сервер выключит файрвол сам.
    #[test]
    fn enabling_is_unverified_when_the_server_cannot_be_reached_at_all() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.scripts.push_back(Err("connection lost".to_string()));
        let result = enable(&mut host, None).unwrap();
        assert_eq!(
            result,
            FirewallActionResult::Unverified {
                reason: "connection refused".to_string(),
                rollback_seconds: 90,
            }
        );
    }

    /// Подтверждение опоздало: сервер уже выключил файрвол сам.
    #[test]
    fn a_confirmation_after_the_deadline_is_reported_as_rolled_back() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.fresh.push_back(Ok(output(10, "expired\n", "")));
        let result = enable(&mut host, None).unwrap();
        assert!(matches!(result, FirewallActionResult::RolledBack { .. }));
        assert_eq!(host.calls_of("script").len(), 1);
    }

    /// Скрипт не смог включить файрвол: это ошибка с причиной, а не успех.
    #[test]
    fn a_firewall_that_could_not_be_enabled_is_an_error_with_the_reason() {
        let mut host = Fake::ufw();
        host.scripts.push_back(Ok(output(
            16,
            "",
            "The firewall could not be enabled\nERROR: problem running ufw-init\n",
        )));
        let failure = refusal(enable(&mut host, None));
        assert_eq!(failure.reason, FirewallReason::Rejected);
        assert!(failure.detail.contains("ufw-init"), "{}", failure.detail);
        assert!(host.calls_of("fresh").is_empty());
    }

    /// Скрипт не запустился (отказ sudo, нет оболочки): это ошибка «ничего
    /// не изменено», а не «возможно, включён».
    #[test]
    fn a_script_that_did_not_start_is_an_error_not_an_unknown_outcome() {
        for status in [1, 126, 127] {
            let mut host = Fake::ufw();
            host.scripts
                .push_back(Ok(output(status, "", "sudo: a password is required")));
            let failure = refusal(enable(&mut host, None));
            assert_eq!(failure.reason, FirewallReason::NotStarted);
            assert_eq!(failure.detail, "sudo: a password is required");
            assert!(host.calls_of("fresh").is_empty());
        }
    }

    /// Связь оборвалась во время включения, или ответ скрипта непонятен:
    /// успех не сообщается.
    #[test]
    fn an_unclear_answer_of_the_script_is_never_a_success() {
        for answer in [
            Err("connection lost".to_string()),
            Ok(output(0, "armed /etc\n", "")),
            Ok(output(0, "", "")),
            Ok(output(0, "enabled\n", "")),
            Ok(output(3, "", "unexpected")),
        ] {
            let mut host = Fake::ufw();
            host.scripts.push_back(answer);
            let result = enable(&mut host, None).unwrap();
            assert!(
                matches!(result, FirewallActionResult::Unverified { .. }),
                "{result:?}"
            );
            assert!(host.calls_of("fresh").is_empty());
        }
    }
}
