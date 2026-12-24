//! Включение файрвола: план, скрипт с откатом по сроку и подтверждение
//! доступа новым SSH-соединением.

use super::host::Host;
use super::{require_provider, Provider};
use crate::models::{FirewallActionResult, FirewallEnablePlan, SshPortSource};
use std::time::Duration;

/// Скрипт включения с откатом; тот же файл проверяют сценарии в
/// `scripts/firewall/`.
pub(super) const ENABLE_SCRIPT: &str = include_str!("../scripts/firewall_enable.sh");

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

/// Называет ли запись портов (`22`, `22,80`, `1000:2000`) нужный порт.
/// Разделитель диапазона у UFW — двоеточие, у firewalld — дефис.
pub(super) fn names_port(spec: &str, port: u16, range_separator: char) -> bool {
    spec.split(',')
        .any(|item| match item.split_once(range_separator) {
            Some((from, to)) => match (from.parse::<u16>(), to.parse::<u16>()) {
                (Ok(from), Ok(to)) => (from..=to).contains(&port),
                _ => false,
            },
            None => item.parse::<u16>() == Ok(port),
        })
}

/// Есть ли среди правил `ufw show added` разрешающее входящие соединения на
/// порт по TCP. Считаются только правила, которые называют порт: правило
/// «разрешить всё с адреса» порт не называет и за правило для SSH не
/// принимается. Адрес источника не сопоставляется с адресом клиента: хватает
/// ли правила нам, покажет проверка новым соединением.
pub(super) fn ufw_allows_port(show_added: &str, port: u16) -> bool {
    show_added.lines().any(|line| {
        let mut tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.first() != Some(&"ufw") {
            return false;
        }
        // Текст комментария к правилу в разбор не идёт.
        if let Some(comment) = tokens.iter().position(|token| *token == "comment") {
            tokens.truncate(comment);
        }
        if !matches!(tokens.get(1), Some(&"allow") | Some(&"limit")) {
            return false;
        }
        let rest = &tokens[2..];
        if rest.first() == Some(&"out") {
            return false;
        }
        let keyword = |name: &str| rest.iter().position(|token| *token == name);
        let value_after = |index: usize| rest.get(index + 1).copied();
        if keyword("from").is_none() && keyword("to").is_none() && keyword("proto").is_none() {
            // Короткая запись: `allow 22/tcp`, `allow in 22`, `limit OpenSSH`.
            let Some(spec) = rest.iter().find(|token| **token != "in") else {
                return false;
            };
            let (ports, protocol) = match spec.split_once('/') {
                Some((ports, protocol)) => (ports, Some(protocol)),
                None => (*spec, None),
            };
            return protocol != Some("udp")
                && (names_port(ports, port, ':') || is_ssh_profile(ports, port));
        }
        // Полная запись: порт назначения стоит после `to`.
        if keyword("proto").and_then(value_after) == Some("udp") {
            return false;
        }
        let Some(to) = keyword("to") else {
            return false;
        };
        let destination = &rest[to + 1..];
        let after = |name: &str| {
            destination
                .iter()
                .position(|token| *token == name)
                .and_then(|index| destination.get(index + 1))
                .copied()
        };
        after("port").is_some_and(|ports| names_port(ports, port, ':'))
            || after("app").is_some_and(|app| is_ssh_profile(app, port))
    })
}

/// Профиль приложения UFW для sshd: он открывает порт 22.
pub(super) fn is_ssh_profile(name: &str, port: u16) -> bool {
    port == 22 && name.eq_ignore_ascii_case("OpenSSH")
}

/// Разрешает ли зона firewalld входящие соединения на порт по TCP: через
/// службу `ssh` (порт 22) или через список портов. Вход — вывод `--list-all`.
pub(super) fn firewalld_allows_port(list_all: &str, port: u16) -> bool {
    list_all.lines().any(|line| {
        let Some((name, values)) = line.trim().split_once(':') else {
            return false;
        };
        match name {
            "services" => port == 22 && values.split_whitespace().any(|item| item == "ssh"),
            "ports" => values.split_whitespace().any(|item| {
                item.split_once('/').is_some_and(|(ports, protocol)| {
                    protocol == "tcp" && names_port(ports, port, '-')
                })
            }),
            _ => false,
        }
    })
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
    let provider = require_provider(host)?;
    let (ssh_port, ssh_port_source) = current_ssh_port(host)?;
    let rule_exists = match provider {
        Provider::Ufw => ufw_allows_port(&host.root("LC_ALL=C ufw show added")?, ssh_port),
        // firewalld до включения не запущен, поэтому читается его постоянная
        // конфигурация. Если её не прочитать, включение не начинается: иначе
        // пришлось бы добавлять правило вслепую.
        Provider::Firewalld => firewalld_allows_port(
            &host.root("LC_ALL=C firewall-offline-cmd --list-all")?,
            ssh_port,
        ),
    };
    Ok((
        provider,
        FirewallEnablePlan {
            provider: provider.name().to_string(),
            ssh_port,
            ssh_port_source,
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
        return Err(format!(
            "The SSH port of this connection is {} now, not {expected}. Nothing was changed: review the plan again.",
            plan.ssh_port
        ));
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
            Some(dir) => Ok(verify(host, provider, dir)),
            None => Ok(FirewallActionResult::Unverified {
                reason: "The server gave an unexpected answer after enabling the firewall"
                    .to_string(),
                rollback_seconds: ROLLBACK_SECONDS,
            }),
        },
        12 | 16 => Err(format!(
            "The firewall was not enabled. {}",
            output.stderr.trim()
        )),
        // Так завершаются sudo и оболочка, когда скрипт не запустился; сам
        // скрипт этих кодов не возвращает.
        1 | 126 | 127 => Err(format!(
            "The firewall script could not be started, nothing was changed. {}",
            output.stderr.trim()
        )),
        status => Ok(FirewallActionResult::Unverified {
            reason: format!("The enabling script stopped with status {status}"),
            rollback_seconds: ROLLBACK_SECONDS,
        }),
    }
}

/// Подтверждает включение по новому соединению; если оно не проходит,
/// выключает файрвол по прежнему.
pub(super) fn verify(host: &mut dyn Host, provider: Provider, dir: &str) -> FirewallActionResult {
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
    match host.script(&["rollback", dir, provider.name()]) {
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
    use crate::firewall::host::testing::{output, Fake};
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

    /// Правило для порта SSH узнаётся в короткой и полной записи UFW.
    #[test]
    fn an_ufw_rule_that_names_the_port_counts_as_a_rule_for_ssh() {
        let allows =
            |rule: &str, port| ufw_allows_port(&format!("Added user rules:\n{rule}\n"), port);
        assert!(allows("ufw allow 22", 22));
        assert!(allows("ufw allow 22/tcp", 22));
        assert!(allows("ufw limit 22/tcp", 22));
        assert!(allows("ufw allow in 22/tcp", 22));
        assert!(allows("ufw allow 22,80/tcp", 22));
        assert!(allows("ufw allow 2000:3000/tcp", 2222));
        assert!(allows("ufw allow OpenSSH", 22));
        assert!(allows(
            "ufw allow from 203.0.113.5 to any port 2222 proto tcp",
            2222
        ));
        assert!(allows("ufw allow from 203.0.113.5 to any port 2222", 2222));
        assert!(allows("ufw limit in on eth0 to any port 22 proto tcp", 22));
        assert!(allows("ufw allow from 10.0.0.0/8 to any app OpenSSH", 22));
        assert!(allows("ufw allow 22/tcp comment 'deny everything'", 22));
    }

    /// Правила для другого порта, протокола или направления за правило для
    /// SSH не принимаются, как и текст комментария.
    #[test]
    fn other_ufw_rules_do_not_count_as_a_rule_for_ssh() {
        let allows =
            |rule: &str, port| ufw_allows_port(&format!("Added user rules:\n{rule}\n"), port);
        assert!(!allows("(None)", 22));
        assert!(!allows("ufw deny 22/tcp", 22));
        assert!(!allows("ufw reject 22", 22));
        assert!(!allows("ufw allow 22/udp", 22));
        assert!(!allows("ufw allow 80/tcp", 22));
        assert!(!allows("ufw allow 2222/tcp", 22));
        assert!(!allows("ufw allow OpenSSH", 2222));
        assert!(!allows("ufw allow out 22/tcp", 22));
        assert!(!allows("ufw allow from 203.0.113.5", 22));
        assert!(!allows("ufw allow from 203.0.113.5 port 22 to any", 22));
        assert!(!allows("ufw allow from any to any port 22 proto udp", 22));
        assert!(!allows("ufw allow proto udp to any port 22", 22));
        assert!(!allows("ufw allow 80/tcp comment 'to any port 22'", 22));
        assert!(!allows("ufw allow 20:21/tcp", 22));
        assert!(!allows("allow 22/tcp", 22));
    }

    /// firewalld: служба `ssh` открывает порт 22, список портов — названные.
    #[test]
    fn a_firewalld_zone_allows_ssh_by_service_or_by_port() {
        let zone = "public\n  target: default\n  services: dhcpv6-client ssh\n  ports: 8443/tcp 2222/tcp 6000-6010/tcp 53/udp\n  rich rules:\n";
        assert!(firewalld_allows_port(zone, 22));
        assert!(firewalld_allows_port(zone, 2222));
        assert!(firewalld_allows_port(zone, 6005));
        assert!(!firewalld_allows_port(zone, 53));
        assert!(!firewalld_allows_port(zone, 2022));
        assert!(!firewalld_allows_port(
            "public\n  services: http\n  ports: \n",
            22
        ));
        assert!(!firewalld_allows_port("", 22));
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
        assert!(plan(&mut host)
            .unwrap_err()
            .contains("Neither UFW nor firewalld"));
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
        let error = enable(&mut host, Some(22)).unwrap_err();
        assert!(
            error.contains("2222") && error.contains("Nothing was changed"),
            "{error}"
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
        let error = enable(&mut host, None).unwrap_err();
        assert!(
            error.contains("was not enabled") && error.contains("ufw-init"),
            "{error}"
        );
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
            let error = enable(&mut host, None).unwrap_err();
            assert!(
                error.contains("nothing was changed") && error.contains("a password is required"),
                "{error}"
            );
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
