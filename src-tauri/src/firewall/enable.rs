//! Включение файрвола: план, скрипт с откатом по сроку и подтверждение
//! доступа двумя новыми SSH-соединениями (`verify`).

use super::host::Host;
use super::state::{current, latest};
use super::Provider;
use crate::app_error::Refusal;
use crate::firewall::{Firewall, FirewallActionResult, FirewallEnablePlan, RuleAction};
use crate::firewall_failure::{FirewallFailure, FirewallReason};
use crate::ssh::{ConnectionFailure, ExecOutput};
use crate::AppError;
use std::time::{Duration, Instant};

/// Скрипт включения с откатом; тот же файл проверяют сценарии в
/// `scripts/firewall/`.
pub(super) const ENABLE_SCRIPT: &str = include_str!("../scripts/firewall_change.sh");

/// Через сколько секунд сервер сам выключит файрвол, если приложение не
/// подтвердит доступ. Срок должен вмещать все попытки нового соединения.
pub(super) const ROLLBACK_SECONDS: u32 = 120;

/// Сколько попыток подтвердить доступ делает приложение; в каждой два новых
/// соединения.
pub(super) const VERIFY_ATTEMPTS: u32 = 3;

/// Пауза между попытками.
pub(super) const VERIFY_PAUSE: Duration = Duration::from_secs(3);

/// Пауза, если порт SSH открыт правилом `ufw limit`: оно отклоняет шестое
/// соединение за 30 секунд и считает отклонённые тоже, поэтому более частые
/// повторы держали бы порт закрытым сами.
pub(super) const LIMIT_PAUSE: Duration = Duration::from_secs(31);

/// Если попытки заняли больше этого, новая не начинается. Попытка — это два
/// входа, и на молчащем или медленном сервере она длится до минуты: ещё одна
/// перешла бы срок отката, и вместо причины осталось бы только «срок вышел».
const VERIFY_BUDGET: Duration = Duration::from_secs(30);

/// Сколько соединений подряд открыть, если сервер узнаёт в них прежние.
const KNOWN_TRIES: u32 = 10;

/// Проверяет, что путь из ответа скрипта похож на каталог отката. Вывод
/// сервера — недоверенные данные, а путь вернётся в команду от root.
pub(super) fn valid_rollback_dir(path: &str) -> bool {
    ["/run/servmgrbox-firewall-", "/tmp/servmgrbox-firewall-"]
        .iter()
        .filter_map(|prefix| path.strip_prefix(prefix))
        .any(|suffix| suffix.len() == 6 && suffix.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Строит план включения: порт SSH и правило, которого не хватает. На
/// сервере ничего не меняет.
pub(super) fn plan(host: &mut dyn Host) -> Result<(Provider, FirewallEnablePlan), AppError> {
    let (firewall, plan) = prepare(host)?;
    Ok((firewall.provider, plan))
}

/// Ограничивает ли правило частоту соединений на порт SSH (`ufw limit`).
pub(super) fn limits_ssh(firewall: &Firewall) -> bool {
    firewall
        .rules
        .iter()
        .any(|rule| rule.opens_ssh && rule.action == RuleAction::Limit)
}

/// Читает состояние и строит по нему план включения.
fn prepare(host: &mut dyn Host) -> Result<(Firewall, FirewallEnablePlan), AppError> {
    // Состояние читается тем же путём, что и для экрана: правило для порта
    // SSH в плане и в списке — одно и то же. Если его не прочитать,
    // включение не начинается: иначе пришлось бы добавлять правило вслепую.
    let firewall = current(host)?;
    let provider = firewall.provider;
    let ssh_port = firewall.ssh.port;
    // Считается правило, которое называет порт, даже если оно только для
    // некоторых адресов: расширять его приложение не станет.
    let rule_exists = firewall.rules.iter().any(|rule| rule.opens_ssh);
    let plan = FirewallEnablePlan {
        provider,
        ssh_port,
        ssh_port_source: firewall.ssh.source,
        rule_exists,
        rule_to_add: (!rule_exists).then(|| provider.allow_ssh_text(ssh_port)),
        rollback_seconds: ROLLBACK_SECONDS,
    };
    Ok((firewall, plan))
}

/// Включает файрвол и проверяет, что доступ по SSH сохранился.
pub(super) fn enable(
    host: &mut dyn Host,
    expected_ssh_port: Option<u16>,
) -> Result<FirewallActionResult, AppError> {
    // План строится заново: между показом и подтверждением правила и само
    // соединение могли измениться.
    let (firewall, plan) = prepare(host)?;
    let limited = limits_ssh(&firewall);
    if let Some(expected) = expected_ssh_port.filter(|expected| *expected != plan.ssh_port) {
        return Err(FirewallFailure::about(
            FirewallReason::SshPortChanged,
            plan.ssh_port.to_string(),
            &format!("the plan named port {expected}"),
        )
        .into());
    }
    host.ensure_can_enter()?;
    let port = plan.ssh_port.to_string();
    let seconds = ROLLBACK_SECONDS.to_string();
    let add = if plan.rule_exists { "no" } else { "yes" };
    host.begin_commit();
    let output = match host.script(&["enable", firewall.provider.name(), &port, add, &seconds]) {
        Ok(output) => output,
        // Связь оборвалась, пока скрипт работал. Включился ли файрвол,
        // неизвестно; если включился, откат взведён.
        Err(error) => {
            return Ok(FirewallActionResult::Unverified {
                reason: error.to_string(),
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
            Some(dir) => Ok(match verify(host, dir, limited) {
                Verdict::Kept => FirewallActionResult::Done,
                Verdict::RolledBack(reason) => FirewallActionResult::RolledBack { reason },
                Verdict::Unverified(reason) => FirewallActionResult::Unverified {
                    reason,
                    rollback_seconds: ROLLBACK_SECONDS,
                },
                // Включён — значит подтверждение дошло, а ответ на него нет.
                Verdict::Settled(reason) => match latest(host) {
                    Ok(firewall) if firewall.enabled => FirewallActionResult::Done,
                    Ok(_) => FirewallActionResult::RolledBack { reason },
                    Err(_) => FirewallActionResult::Unverified {
                        reason,
                        rollback_seconds: ROLLBACK_SECONDS,
                    },
                },
            }),
            None => Ok(FirewallActionResult::Unverified {
                reason: "The server gave an unexpected answer after enabling the firewall"
                    .to_string(),
                rollback_seconds: ROLLBACK_SECONDS,
            }),
        },
        12 | 16 => Err(FirewallFailure::about(FirewallReason::Rejected, "", &output.stderr).into()),
        // Так завершаются sudo и оболочка, когда скрипт не запустился; сам
        // скрипт этих кодов не возвращает.
        1 | 126 | 127 => {
            Err(FirewallFailure::about(FirewallReason::NotStarted, "", &output.stderr).into())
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
pub(super) fn disable(host: &mut dyn Host) -> Result<FirewallActionResult, AppError> {
    let firewall = latest(host)?;
    host.begin_commit();
    let output = host.run(firewall.provider.disable_command())?;
    if output.exit_code != 0 {
        return Err(FirewallFailure::about(
            FirewallReason::Rejected,
            "",
            &format!("{}\n{}", output.stderr, output.stdout),
        )
        .into());
    }
    Ok(FirewallActionResult::Done)
}

/// Чем закончилась проверка доступа после изменения.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Новые соединения прошли, изменение остаётся.
    Kept,
    /// Соединение не прошло, прежнее состояние возвращено; причина сбоя.
    RolledBack(String),
    /// Откат на сервере уже не ждёт: он либо сработал, либо отменён
    /// подтверждением, ответ на которое не дошёл. Что из двух, видно только
    /// по состоянию файрвола.
    Settled(String),
    /// Ни подтвердить, ни отменить не удалось; сервер отменит изменение сам.
    Unverified(String),
}

/// Подтверждает изменение новым соединением. Если сервер помнил такое и до
/// изменения (код 14), оно ничего не доказывает, и сразу открывается другое:
/// использованную запись ядро уже забыло.
fn confirm(host: &mut dyn Host, dir: &str, started: Instant) -> Result<ExecOutput, AppError> {
    let mut output = host.confirm_anew(dir)?;
    for _ in 1..KNOWN_TRIES {
        let late = host.now().duration_since(started) >= VERIFY_BUDGET;
        if output.exit_code != 14 || late {
            break;
        }
        output = host.confirm_anew(dir)?;
    }
    Ok(output)
}

/// Подтверждает изменение, если проходят два новых соединения подряд; иначе
/// отменяет его по прежнему. Что отменять, знает скрипт на сервере.
///
/// Одному соединению верить нельзя: ядро сервера помнит открытыми соединения,
/// которые закрылись при выключенном файрволе, и новое с того же адреса и порта
/// пропускает мимо правил (`scripts/firewall/real-connections.sh`). Порты обоих
/// случайны, поэтому вместе они ошибаются намного реже. Где ядро показывает
/// свою таблицу, такое соединение узнаёт и сам сервер (`confirm`).
///
/// `limited` — частоту соединений ограничивает правило файрвола: отказ может
/// значить, что их было много, и следующая попытка ждёт дольше.
pub(super) fn verify(host: &mut dyn Host, dir: &str, limited: bool) -> Verdict {
    let mut reason = String::new();
    let started = host.now();
    for attempt in 0..VERIFY_ATTEMPTS {
        if attempt > 0 {
            if host.now().duration_since(started) >= VERIFY_BUDGET {
                break;
            }
            host.pause(if limited { LIMIT_PAUSE } else { VERIFY_PAUSE });
        }
        let confirmed = host.enter_anew().and_then(|()| confirm(host, dir, started));
        match confirmed {
            Ok(output) if output.exit_code == 0 && output.stdout.trim() == "confirmed" => {
                return Verdict::Kept;
            }
            // Сбой прежней попытки объясняет исход лучше, чем сам срок.
            Ok(output) if output.exit_code == 10 => {
                if reason.is_empty() {
                    reason = "Access could not be confirmed before the deadline".to_string();
                }
                return Verdict::Settled(reason);
            }
            Ok(output) if output.exit_code == 14 => {
                reason = "The server took every new connection for one it already knew".to_string();
            }
            // Соединение прошло, но скрипт ответил непонятно. Повтор ничего
            // не даст; изменение отменяется ниже.
            Ok(output) => {
                reason = format!(
                    "The confirmation stopped with status {}: {}",
                    output.exit_code,
                    output.stderr.trim()
                );
                break;
            }
            // Причина уходит в отчёт текстом, без пометки сбоя подключения.
            Err(error) => {
                reason = error.to_string();
                // Агента, который не подписал, второй раз не спрашивают.
                if ConnectionFailure::of(&error).is_some_and(|failure| failure.step.is_agent()) {
                    break;
                }
            }
        }
    }
    match host.script(&["rollback", dir]) {
        Ok(output) if output.exit_code == 0 && output.stdout.trim() == "rolled-back" => {
            Verdict::RolledBack(reason)
        }
        Ok(output) if output.exit_code == 11 && output.stdout.trim() == "gone" => {
            Verdict::Settled(reason)
        }
        _ => Verdict::Unverified(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firewall::host::testing::{output, refusal, Fake};
    use crate::firewall::{FirewallGap, SshPortSource};
    use crate::ssh::ConnectionStep;

    const DIR: &str = "/run/servmgrbox-firewall-Ab12Cd";

    /// Ответ скрипта «включён, откат взведён».
    fn armed() -> Result<ExecOutput, AppError> {
        Ok(output(0, &format!("armed {DIR}\n"), ""))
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
        assert_eq!(host.calls_of("script"), ["script enable ufw 2222 yes 120"]);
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
        assert_eq!(host.calls_of("script"), ["script enable ufw 2222 no 120"]);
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
        assert_eq!(host.calls_of("script")[1], format!("script rollback {DIR}"));
    }

    /// Агент не подписал вход: откат сразу, второй раз его не спрашивают.
    #[test]
    fn an_agent_that_did_not_sign_is_not_asked_again() {
        for step in [
            ConnectionStep::AgentRefused,
            ConnectionStep::AgentSilent,
            ConnectionStep::AgentUnavailable,
        ] {
            let mut host = Fake::ufw();
            host.scripts.push_back(Ok(output(0, "rolled-back\n", "")));
            let unsigned = ConnectionFailure {
                step,
                server_id: "web".to_string(),
                server: "web".to_string(),
                host: "web".to_string(),
                port: 22,
                detail: String::new(),
                target: None,
                message: "no signature".to_string(),
                login: None,
                counted: false,
            };
            host.entries.push_back(Err(unsigned.into()));
            assert_eq!(
                verify(&mut host, DIR, false),
                Verdict::RolledBack("no signature".to_string())
            );
            assert_eq!(host.calls_of("enter").len(), 1, "{step:?}");
        }
    }

    /// Вторая попытка соединения удалась: отката нет.
    #[test]
    fn a_later_attempt_can_still_confirm() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.fresh.push_back(Err("timed out".into()));
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
        assert_eq!(enable(&mut host, None).unwrap(), FirewallActionResult::Done);
        assert_eq!(host.calls_of("script").len(), 1);
    }

    /// Первое соединение проходит, а второе нет: так бывает, когда первое сошло
    /// за уже открытое. Изменение отменяется с причиной второго.
    #[test]
    fn one_connection_that_got_through_confirms_nothing() {
        let mut host = Fake::ufw();
        host.scripts.push_back(Ok(output(0, "rolled-back\n", "")));
        assert_eq!(
            verify(&mut host, DIR, false),
            Verdict::RolledBack("connection refused".to_string())
        );
        let attempt = ["enter".to_string(), format!("fresh confirm {DIR}")];
        let pause = ["pause 3".to_string()];
        let mut wanted = [&attempt[..], &pause, &attempt, &pause, &attempt].concat();
        wanted.push(format!("script rollback {DIR}"));
        assert_eq!(host.calls, wanted);
    }

    /// Первое соединение не прошло: второе в этой попытке не открывается, а
    /// следующая попытка снова начинает с первого.
    #[test]
    fn an_attempt_starts_over_when_the_first_connection_fails() {
        let mut host = Fake::ufw();
        host.entries.push_back(Err("timed out".into()));
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
        assert_eq!(verify(&mut host, DIR, false), Verdict::Kept);
        let confirm = format!("fresh confirm {DIR}");
        assert_eq!(host.calls, ["enter", "pause 3", "enter", confirm.as_str()]);
    }

    /// Сервер помнил соединение и до изменения: оно ничего не подтверждает, и
    /// без паузы открывается следующее. Бесконечно так не продолжается.
    #[test]
    fn a_connection_the_server_already_knew_confirms_nothing() {
        let known = || Ok(output(14, "known\n", ""));
        let mut host = Fake::ufw();
        host.fresh = [known(), known(), Ok(output(0, "confirmed\n", ""))].into();
        assert_eq!(verify(&mut host, DIR, false), Verdict::Kept);
        assert_eq!(host.calls_of("fresh").len(), 3);
        assert!(host.calls_of("pause").is_empty());

        // После узнанных соединений порт оказался закрыт.
        let mut host = Fake::ufw();
        host.fresh = [known(), Err("timed out".into())].into();
        host.slow = Duration::from_secs(16);
        host.scripts.push_back(Ok(output(0, "rolled-back\n", "")));
        assert_eq!(
            verify(&mut host, DIR, false),
            Verdict::RolledBack("timed out".to_string())
        );

        let mut host = Fake::ufw();
        host.fresh = (0..99).map(|_| known()).collect();
        host.scripts.push_back(Ok(output(0, "rolled-back\n", "")));
        assert!(matches!(
            verify(&mut host, DIR, false),
            Verdict::RolledBack(reason) if reason.contains("already knew")
        ));
        assert_eq!(host.calls_of("fresh").len(), 30);
    }

    /// Порт SSH открыт через `ufw limit`: частый повтор отклонили бы снова,
    /// поэтому попытка повторяется, когда ограничение отпустит. Больше одного
    /// раза ждать незачем.
    #[test]
    fn a_limited_port_is_tried_again_after_the_limit() {
        let mut host = Fake::ufw();
        host.show_added = "Added user rules:\nufw limit 2222/tcp\n";
        host.scripts.push_back(armed());
        host.fresh.push_back(Err("connection refused".into()));
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
        assert_eq!(enable(&mut host, None).unwrap(), FirewallActionResult::Done);
        assert_eq!(host.calls_of("pause"), ["pause 31"]);

        let mut host = Fake::ufw();
        host.scripts.push_back(Ok(output(0, "rolled-back\n", "")));
        assert!(matches!(
            verify(&mut host, DIR, true),
            Verdict::RolledBack(_)
        ));
        assert_eq!(host.calls_of("fresh").len(), 2);
    }

    /// Не работает ни новое, ни прежнее соединение: исход не подтверждён,
    /// сервер выключит файрвол сам.
    #[test]
    fn enabling_is_unverified_when_the_server_cannot_be_reached_at_all() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.scripts.push_back(Err("connection lost".into()));
        let result = enable(&mut host, None).unwrap();
        assert_eq!(
            result,
            FirewallActionResult::Unverified {
                reason: "connection refused".to_string(),
                rollback_seconds: 120,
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
            host.scripts.push_back(answer.map_err(AppError::from));
            let result = enable(&mut host, None).unwrap();
            assert!(
                matches!(result, FirewallActionResult::Unverified { .. }),
                "{result:?}"
            );
            assert!(host.calls_of("fresh").is_empty());
        }
    }

    /// Выключение выполняет команду своего файрвола, а отказ — это отказ с
    /// ответом программы.
    #[test]
    fn disabling_runs_the_command_of_the_installed_firewall() {
        let mut host = Fake::ufw();
        assert_eq!(disable(&mut host).unwrap(), FirewallActionResult::Done);
        assert_eq!(host.calls_of("run"), ["run ufw disable"]);
        assert!(host.committed);
        let mut host = Fake {
            provider: "firewalld",
            ..Fake::ufw()
        };
        disable(&mut host).unwrap();
        assert_eq!(
            host.calls_of("run"),
            ["run systemctl disable --now firewalld"]
        );
        let mut host = Fake::ufw();
        host.runs.push_back(Ok(output(1, "", "ERROR: busy")));
        let failure = refusal(disable(&mut host));
        assert_eq!(
            (failure.reason, failure.detail.as_str()),
            (FirewallReason::Rejected, "ERROR: busy")
        );
    }

    /// Сервер молчит: после долгой неудачной попытки изменение отменяется
    /// сразу, до срока, и причина — сбой соединения, а не срок.
    #[test]
    fn a_silent_server_is_not_asked_past_the_deadline() {
        let mut host = Fake::ufw();
        host.slow = Duration::from_secs(31);
        host.fresh.push_back(Err("timed out".into()));
        host.scripts.push_back(Ok(output(0, "rolled-back\n", "")));
        assert_eq!(
            verify(&mut host, DIR, false),
            Verdict::RolledBack("timed out".to_string())
        );
        assert_eq!(host.calls_of("fresh").len(), 1);
    }

    /// Срок всё-таки вышел: названа причина прежней попытки, если она есть.
    #[test]
    fn an_expired_deadline_does_not_hide_the_reason() {
        for (before, reason) in [
            (Some("no route"), "no route"),
            (None, "Access could not be confirmed before the deadline"),
        ] {
            let mut host = Fake::ufw();
            if let Some(error) = before {
                host.fresh.push_back(Err(error.to_string().into()));
            }
            host.fresh.push_back(Ok(output(10, "", "")));
            assert_eq!(
                verify(&mut host, DIR, false),
                Verdict::Settled(reason.to_string())
            );
        }
    }

    /// Подтверждение дошло, а ответ на него — нет. Каталога отката больше
    /// нет, и что случилось, решает состояние: включён — значит включён.
    #[test]
    fn a_lost_answer_to_the_confirmation_is_settled_by_the_state() {
        const ON: &str =
            "MARK ufw\nactive yes\nincoming deny\nMARK ufw-rules\nufw allow 2222/tcp\n";
        const OFF: &str =
            "MARK ufw\nactive no\nincoming deny\nMARK ufw-rules\nufw allow 2222/tcp\n";
        for (after, wanted) in [
            (ON, FirewallActionResult::Done),
            (
                OFF,
                FirewallActionResult::RolledBack {
                    reason: "connection lost".to_string(),
                },
            ),
            (
                "BROKEN",
                FirewallActionResult::Unverified {
                    reason: "connection lost".to_string(),
                    rollback_seconds: 120,
                },
            ),
        ] {
            // Повтор узнаёт, что каталога нет.
            let mut host = Fake::ufw();
            host.states = [OFF.to_string(), after.to_string()].into();
            host.scripts.push_back(armed());
            host.fresh.push_back(Err("connection lost".into()));
            host.fresh.push_back(Ok(output(10, "expired\n", "")));
            assert_eq!(enable(&mut host, None).unwrap(), wanted);

            // Потерян ответ последней попытки: то же узнаёт откат.
            let mut host = Fake::ufw();
            host.states = [OFF.to_string(), after.to_string()].into();
            host.slow = Duration::from_secs(31);
            host.scripts.push_back(armed());
            host.fresh.push_back(Err("connection lost".into()));
            host.scripts.push_back(Ok(output(11, "gone\n", "")));
            assert_eq!(enable(&mut host, None).unwrap(), wanted);
        }
    }

    /// Откат не удался: прежнего состояния ещё нет, и о нём не сказано.
    #[test]
    fn a_rollback_that_failed_is_not_reported_as_done() {
        let mut host = Fake::ufw();
        host.scripts.push_back(armed());
        host.scripts
            .push_back(Ok(output(17, "", "ERROR: problem running")));
        assert!(matches!(
            enable(&mut host, None).unwrap(),
            FirewallActionResult::Unverified { .. }
        ));
    }

    /// Пока сервер может отменить прошлое изменение, новое не начинается;
    /// выключить файрвол можно и тогда.
    #[test]
    fn nothing_new_is_started_while_a_rollback_is_pending() {
        let pending =
            "MARK rollback\npending yes\nMARK ufw\nactive yes\nincoming deny\nMARK ufw-rules\n";
        let mut host = Fake::ufw();
        host.states.push_back(pending.to_string());
        assert_eq!(
            refusal(enable(&mut host, None)).reason,
            FirewallReason::RollbackPending
        );
        assert!(!host.committed);
        assert_eq!(disable(&mut host).unwrap(), FirewallActionResult::Done);
    }
}
