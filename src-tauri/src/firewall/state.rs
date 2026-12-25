//! Состояние файрвола: что отвечает `scripts/firewall_state.sh` и что из
//! этого следует — какой файрвол показывать, что он делает с неназванными
//! портами и открыт ли порт SSH-соединения.

use super::host::Host;
use super::rules::{app_ports, firewalld_rules, opens, service_ports, ssh_access, ufw_rule, zone};
use crate::firewall_failure::{FirewallFailure, FirewallReason};
use crate::models::{
    Firewall, FirewallGap, FirewallProvider, FirewallRule, FirewallState, FirewallZone, RuleScope,
    SshPort, SshPortSource, UnlistedPorts,
};
use crate::script_output::{new_mark, sections};
use crate::ssh::{command_error, quote_shell, sanitize_remote_message};
use std::collections::HashMap;

/// Что на сервере видно без прав root: какие файрволы установлены и строка
/// `SSH_CONNECTION` (под sudo этой переменной уже нет). `sbin` добавлен в
/// `PATH`: у обычного пользователя его там может не быть.
const LOOK: &str = "PATH=$PATH:/usr/sbin:/sbin; command -v ufw >/dev/null 2>&1 && echo ufw; command -v firewall-cmd >/dev/null 2>&1 && echo firewalld; echo \"connection $SSH_CONNECTION\"";

/// То, что видно без прав root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Surface {
    pub installed: Vec<FirewallProvider>,
    pub ssh_port: u16,
    pub ssh_port_source: SshPortSource,
    /// Адрес, на который сервер принял соединение: по нему ищется зона firewalld.
    pub server_address: Option<String>,
}

/// Разбирает ответ команды `LOOK`. Порт берётся из четвёртого поля
/// `SSH_CONNECTION`; если сервер его не сообщил, остаётся порт из профиля.
pub(super) fn surface(output: &str, profile_port: u16) -> Surface {
    let mut found = Surface {
        installed: vec![],
        ssh_port: profile_port,
        ssh_port_source: SshPortSource::Profile,
        server_address: None,
    };
    for line in output.lines() {
        match line.trim() {
            "ufw" => found.installed.push(FirewallProvider::Ufw),
            "firewalld" => found.installed.push(FirewallProvider::Firewalld),
            other => {
                let Some(connection) = other.strip_prefix("connection ") else {
                    continue;
                };
                let fields: Vec<&str> = connection.split_whitespace().collect();
                if let [_, _, address, port] = fields.as_slice() {
                    if let Some(port) = port.parse::<u16>().ok().filter(|port| *port != 0) {
                        found.ssh_port = port;
                        found.ssh_port_source = SshPortSource::Connection;
                        found.server_address = address
                            .parse::<std::net::IpAddr>()
                            .ok()
                            .map(|address| address.to_string());
                    }
                }
            }
        }
    }
    found
}

/// Что получилось из ответа скрипта состояния.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reading {
    Read(Box<Firewall>),
    /// Программа файрвола ответила ошибкой; её слова.
    Failed(String),
    /// Скрипт не нашёл ни одного файрвола.
    Absent,
}

/// Значение строки «слово значение» в части ответа.
fn fact<'a>(lines: &[&'a str], name: &str) -> Option<&'a str> {
    lines
        .iter()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .map(str::trim)
}

/// Проставляет правилам признак «открывает порт SSH» и собирает итог.
fn finish(
    provider: FirewallProvider,
    other: bool,
    enabled: bool,
    unlisted: UnlistedPorts,
    zone: Option<FirewallZone>,
    mut rules: Vec<FirewallRule>,
    surface: &Surface,
) -> Reading {
    let port = surface.ssh_port;
    for rule in &mut rules {
        rule.opens_ssh = opens(rule, port, provider);
    }
    // У работающего firewalld действует то, что есть в работающих настройках.
    let acting: Vec<&FirewallRule> = rules
        .iter()
        .filter(|rule| !(enabled && rule.scope == RuleScope::Permanent))
        .collect();
    let access = ssh_access(provider, &acting, unlisted, port);
    Reading::Read(Box::new(Firewall {
        provider,
        other,
        enabled,
        unlisted,
        ssh: SshPort {
            port,
            source: surface.ssh_port_source,
            access,
        },
        zone,
        rules,
    }))
}

/// Разбирает ответ `firewall_state.sh`. Если установлены оба файрвола,
/// показан работающий; если не работает ни один или работают оба — UFW.
pub(super) fn reading(output: &str, mark: &str, surface: &Surface) -> Reading {
    let parts: HashMap<&str, Vec<&str>> = sections(output, mark);
    let ufw = parts.get("ufw");
    let firewalld = parts.get("firewalld");
    let ufw_active = ufw.is_some_and(|facts| fact(facts, "active") == Some("yes"));
    let firewalld_running = firewalld.is_some_and(|facts| fact(facts, "running") == Some("yes"));
    // Сбой одной программы важен, пока не видно, что работает другая: иначе
    // «неизвестно» превратилось бы в «выключен».
    if !ufw_active && !firewalld_running {
        let failed = ["ufw-failed", "firewalld-failed"]
            .iter()
            .find_map(|name| parts.get(name));
        if let Some(failed) = failed {
            return Reading::Failed(sanitize_remote_message(&failed.join("\n")));
        }
    }
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    match (ufw, firewalld) {
        (Some(facts), other) if ufw_active || !firewalld_running => {
            let apps = app_ports(lines("ufw-apps"));
            let rules = lines("ufw-rules")
                .iter()
                .filter_map(|line| ufw_rule(line, &apps))
                .collect();
            let unlisted = match fact(facts, "incoming") {
                Some("allow") => UnlistedPorts::Allow,
                Some("deny" | "reject") => UnlistedPorts::Deny,
                _ => UnlistedPorts::Unknown,
            };
            finish(
                FirewallProvider::Ufw,
                other.is_some(),
                ufw_active,
                unlisted,
                None,
                rules,
                surface,
            )
        }
        (other, Some(facts)) => {
            if let Some(failed) = parts.get("firewalld-failed") {
                return Reading::Failed(sanitize_remote_message(&failed.join("\n")));
            }
            let permanent = zone(lines("firewalld-permanent"));
            let runtime = parts.get("firewalld-runtime").map(|lines| zone(lines));
            let services = service_ports(lines("firewalld-services"));
            let rules = firewalld_rules(runtime.as_ref(), &permanent, &services);
            let acting = runtime.as_ref().unwrap_or(&permanent);
            let unlisted = match acting.target.as_str() {
                "ACCEPT" => UnlistedPorts::Allow,
                "default" | "DROP" | "%%REJECT%%" | "REJECT" => UnlistedPorts::Deny,
                _ => UnlistedPorts::Unknown,
            };
            let name = fact(facts, "zone").unwrap_or_default().to_string();
            let others = fact(facts, "zones")
                .unwrap_or_default()
                .split_whitespace()
                .filter(|other| *other != name)
                .map(str::to_string)
                .collect();
            finish(
                FirewallProvider::Firewalld,
                other.is_some(),
                firewalld_running,
                unlisted,
                Some(FirewallZone { name, others }),
                rules,
                surface,
            )
        }
        _ => Reading::Absent,
    }
}

/// Смотрит, какие файрволы установлены и на какой порт пришло соединение.
/// Команда обёрнута в `sh -c`: оболочка входа пользователя может не
/// понимать синтаксис POSIX.
pub(super) fn look(host: &mut dyn Host) -> Result<Surface, String> {
    let output = host.exec(&format!("sh -c {}", quote_shell(LOOK)))?;
    if output.exit_code != 0 {
        return Err(command_error(&output));
    }
    Ok(surface(&output.stdout, host.profile_port()))
}

/// Может ли сервер ещё отменить прошлое изменение.
fn rollback_pending(output: &str, mark: &str) -> bool {
    sections(output, mark)
        .get("rollback")
        .is_some_and(|facts| fact(facts, "pending") == Some("yes"))
}

/// Читает состояние файрвола. Без прав root оно неизвестно: об этом и
/// сказано, файрвол не назван выключенным. На сервере ничего не меняет.
pub(super) fn read(host: &mut dyn Host) -> Result<FirewallState, String> {
    observe(host).map(|(state, _)| state)
}

/// Как `read`, и ждёт ли на сервере откат прошлого изменения.
fn observe(host: &mut dyn Host) -> Result<(FirewallState, bool), String> {
    let surface = look(host)?;
    if surface.installed.is_empty() {
        return Ok((FirewallState::Absent, false));
    }
    let unknown = |reason, detail| {
        let state = FirewallState::Unknown {
            installed: surface.installed.clone(),
            reason,
            detail,
        };
        Ok((state, false))
    };
    if let Some((reason, detail)) = host.root_gap()? {
        return unknown(reason, detail);
    }
    let mark = new_mark();
    let address = surface.server_address.as_deref().unwrap_or_default();
    let output = host.state(&[&mark, address])?;
    match reading(&output, &mark, &surface) {
        Reading::Read(firewall) => Ok((
            FirewallState::Read { firewall },
            rollback_pending(&output, &mark),
        )),
        Reading::Failed(detail) => unknown(FirewallGap::Failed, detail),
        // Программа была видна пользователю, а root её не нашёл: скрипт
        // не ответил ни одной частью.
        Reading::Absent => unknown(FirewallGap::Failed, String::new()),
    }
}

/// Файрвол сервера перед изменением. Если его нет или состояние неизвестно —
/// отказ с причиной: действовать вслепую нельзя. Отказ и тогда, когда сервер
/// ещё может отменить прошлое изменение: откат вернул бы правила, записанные
/// до него, и стёр бы новое.
pub(super) fn current(host: &mut dyn Host) -> Result<Firewall, String> {
    let (state, pending) = observe(host)?;
    if pending {
        return Err(FirewallFailure::new(FirewallReason::RollbackPending).into_error());
    }
    known(state)
}

/// Файрвол сервера, даже если прошлое изменение ещё может быть отменено: для
/// чтения после изменения и для выключения.
pub(super) fn latest(host: &mut dyn Host) -> Result<Firewall, String> {
    known(read(host)?)
}

/// Прочитанный файрвол или отказ с причиной, по которой его нет.
fn known(state: FirewallState) -> Result<Firewall, String> {
    match state {
        FirewallState::Read { firewall } => Ok(*firewall),
        FirewallState::Unknown { reason, detail, .. } => {
            Err(FirewallFailure::from_gap(reason, &detail).into_error())
        }
        FirewallState::Absent => {
            Err(FirewallFailure::new(FirewallReason::NotInstalled).into_error())
        }
    }
}

/// Вывод о порте SSH из ответа скрипта: для тестов.
#[cfg(test)]
fn firewall_access(output: &str, port: u16) -> crate::models::SshAccess {
    let surface = Surface {
        installed: vec![],
        ssh_port: port,
        ssh_port_source: SshPortSource::Connection,
        server_address: None,
    };
    match reading(output, "MARK", &surface) {
        Reading::Read(firewall) => firewall.ssh.access,
        other => panic!("{other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firewall::host::testing::Fake;
    use crate::models::{RuleAction, SshAccess};

    /// Ответ скрипта состояния на сервере с UFW: выключен, три правила.
    const UFW: &str = "motd\nMARK ufw\nversion 0.36.2\nactive no\nincoming deny\nMARK ufw-rules\nufw allow SSH\nufw allow from 10.0.0.0/8 to any port 5432 proto tcp\nufw deny 8080\nMARK ufw-apps\n[SSH]\ntitle=SSH server\nports=22/tcp\n";

    /// Ответ скрипта на сервере с работающим firewalld (firewalld 1.3.3).
    const FIREWALLD: &str = "MARK firewalld\nrunning yes\nzone public\nzones public dmz \nMARK firewalld-runtime\npublic (active)\n  target: default\n  services: dhcpv6-client ssh\n  ports: 9090/tcp\n  rich rules: \nMARK firewalld-permanent\npublic\n  target: default\n  services: dhcpv6-client ssh\n  ports: 7000/tcp\n  rich rules: \nMARK firewalld-services\nservice dhcpv6-client\n  <port protocol=\"udp\" port=\"546\"/>\nservice ssh\n  <port protocol=\"tcp\" port=\"22\"/>\n";

    /// Соединение принято на порту 22 адреса 192.0.2.10.
    fn on_port(port: u16) -> Surface {
        Surface {
            installed: vec![FirewallProvider::Ufw],
            ssh_port: port,
            ssh_port_source: SshPortSource::Connection,
            server_address: Some("192.0.2.10".to_string()),
        }
    }

    /// Прочитанный файрвол; тест падает, если его нет.
    fn firewall(output: &str, port: u16) -> Firewall {
        match reading(output, "MARK", &on_port(port)) {
            Reading::Read(firewall) => *firewall,
            other => panic!("{other:?}"),
        }
    }

    /// Без root видно, что установлено и на какой порт пришло соединение.
    #[test]
    fn the_surface_names_the_firewalls_and_the_port() {
        let found = surface(
            "ufw\nfirewalld\nconnection 198.51.100.7 51000 192.0.2.10 2222\n",
            22,
        );
        assert_eq!(
            found.installed,
            [FirewallProvider::Ufw, FirewallProvider::Firewalld]
        );
        assert_eq!(
            (found.ssh_port, found.ssh_port_source),
            (2222, SshPortSource::Connection)
        );
        assert_eq!(found.server_address.as_deref(), Some("192.0.2.10"));
        let found = surface(
            "firewalld\nconnection 2001:db8::7 51000 2001:db8::10 22\n",
            2222,
        );
        assert_eq!(found.ssh_port, 22);
        assert_eq!(found.server_address.as_deref(), Some("2001:db8::10"));
        // Сервер не сообщил порт: остаётся порт профиля, и это предположение.
        for answer in [
            "ufw\nconnection \n",
            "ufw\n",
            "connection a b c 0\n",
            "connection a b $(id) 22\n",
        ] {
            let found = surface(answer, 2200);
            assert_eq!(
                (found.ssh_port, found.ssh_port_source),
                (
                    if answer.contains("$(id)") { 22 } else { 2200 },
                    if answer.contains("$(id)") {
                        SshPortSource::Connection
                    } else {
                        SshPortSource::Profile
                    }
                ),
                "{answer}"
            );
            // В команду от root уходит только разобранный адрес.
            assert_eq!(found.server_address, None, "{answer}");
        }
        assert!(surface("connection a b c 22\n", 22).installed.is_empty());
    }

    /// Правила выключенного UFW прочитаны, и порт SSH открыт профилем.
    #[test]
    fn the_rules_of_a_disabled_ufw_are_read() {
        let firewall = firewall(UFW, 22);
        assert_eq!(firewall.provider, FirewallProvider::Ufw);
        assert!(!firewall.enabled && !firewall.other);
        assert_eq!(firewall.unlisted, UnlistedPorts::Deny);
        assert_eq!(firewall.zone, None);
        let rules: Vec<(&str, RuleAction, bool)> = firewall
            .rules
            .iter()
            .map(|rule| (rule.id.as_str(), rule.action, rule.opens_ssh))
            .collect();
        assert_eq!(
            rules,
            [
                ("allow SSH", RuleAction::Allow, true),
                (
                    "allow from 10.0.0.0/8 to any port 5432 proto tcp",
                    RuleAction::Allow,
                    false
                ),
                ("deny 8080", RuleAction::Deny, false),
            ]
        );
        assert_eq!(
            firewall.ssh,
            SshPort {
                port: 22,
                source: SshPortSource::Connection,
                access: SshAccess::Rules {
                    ids: vec!["allow SSH".to_string()]
                }
            }
        );
        // Соединение пришло на другой порт: правила для него нет.
        assert_eq!(super::firewall_access(UFW, 2222), SshAccess::Closed);
    }

    /// Политика «разрешать» открывает порт без правила; «(None)» — не правило.
    #[test]
    fn the_policy_of_ufw_is_read() {
        let allow = "MARK ufw\nversion 0.36.2\nactive yes\nincoming allow\nMARK ufw-rules\n(None)\nMARK ufw-apps\n";
        let firewall = firewall(allow, 22);
        assert!(firewall.enabled && firewall.rules.is_empty());
        assert_eq!(firewall.unlisted, UnlistedPorts::Allow);
        assert_eq!(firewall.ssh.access, SshAccess::Policy);
        let unknown = allow.replace("incoming allow", "incoming unknown");
        assert_eq!(firewall_access(&unknown, 22), SshAccess::Unknown);
        let reject = allow.replace("incoming allow", "incoming reject");
        assert_eq!(firewall_access(&reject, 22), SshAccess::Closed);
    }

    /// У работающего firewalld показана зона соединения, а правила, которые
    /// есть только в одних настройках, отмечены.
    #[test]
    fn a_running_firewalld_is_read_with_its_zone() {
        let firewall = firewall(FIREWALLD, 22);
        assert_eq!(firewall.provider, FirewallProvider::Firewalld);
        assert!(firewall.enabled);
        assert_eq!(
            firewall.zone,
            Some(FirewallZone {
                name: "public".to_string(),
                others: vec!["dmz".to_string()]
            })
        );
        let scopes: Vec<(&str, RuleScope)> = firewall
            .rules
            .iter()
            .map(|rule| (rule.id.as_str(), rule.scope))
            .collect();
        assert_eq!(
            scopes,
            [
                ("service dhcpv6-client", RuleScope::Both),
                ("service ssh", RuleScope::Both),
                ("port 9090/tcp", RuleScope::Runtime),
                ("port 7000/tcp", RuleScope::Permanent),
            ]
        );
        assert_eq!(
            firewall.ssh.access,
            SshAccess::Rules {
                ids: vec!["service ssh".to_string()]
            }
        );
        // Правило только в постоянных настройках сейчас порт не открывает,
        // а правило только в работающих открывает.
        assert_eq!(firewall_access(FIREWALLD, 7000), SshAccess::Closed);
        assert_eq!(
            firewall_access(FIREWALLD, 9090),
            SshAccess::Rules {
                ids: vec!["port 9090/tcp".to_string()]
            }
        );
        // У остановленного действовать начнут постоянные настройки.
        let stopped = FIREWALLD
            .replace("running yes", "running no")
            .replace("MARK firewalld-runtime", "MARK unused");
        assert_eq!(
            firewall_access(&stopped, 7000),
            SshAccess::Rules {
                ids: vec!["port 7000/tcp".to_string()]
            }
        );
        let accept = FIREWALLD.replace("target: default", "target: ACCEPT");
        assert_eq!(firewall_access(&accept, 4000), SshAccess::Policy);
    }

    /// Из двух файрволов показан работающий; иначе UFW. Второй отмечен.
    #[test]
    fn the_running_firewall_is_shown_when_both_are_installed() {
        let both = format!("{UFW}{FIREWALLD}");
        let shown = firewall(&both, 22);
        assert_eq!(
            (shown.provider, shown.other),
            (FirewallProvider::Firewalld, true)
        );
        let none = both.replace("running yes", "running no");
        let shown = firewall(&none, 22);
        assert_eq!((shown.provider, shown.other), (FirewallProvider::Ufw, true));
        let all = both.replace("active no", "active yes");
        assert_eq!(firewall(&all, 22).provider, FirewallProvider::Ufw);
    }

    /// Ошибка программы — не пустой список правил.
    #[test]
    fn a_failed_reading_is_not_an_empty_firewall() {
        let failed = "MARK firewalld\nrunning yes\nzone public\nzones\nMARK firewalld-failed\nThe settings of firewalld could not be read. Error: INVALID_ZONE\n";
        match reading(failed, "MARK", &on_port(22)) {
            Reading::Failed(detail) => assert!(detail.contains("INVALID_ZONE"), "{detail}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(reading("", "MARK", &on_port(22)), Reading::Absent);
        // Чужой текст с тем же именем части без метки частью не считается.
        assert_eq!(
            reading("ufw\nactive yes\n", "MARK", &on_port(22)),
            Reading::Absent
        );
    }

    /// Без файрвола root не тревожится; без root состояние неизвестно, а не
    /// «выключен»; адрес сервера уходит скрипту.
    #[test]
    fn the_state_is_unknown_without_root() {
        let mut absent = Fake {
            provider: "",
            ..Fake::ufw()
        };
        assert_eq!(read(&mut absent).unwrap(), FirewallState::Absent);
        assert!(absent.calls_of("gap").is_empty() && absent.calls_of("state").is_empty());

        let mut plain = Fake {
            gap: Some((FirewallGap::PasswordMissing, String::new())),
            ..Fake::ufw()
        };
        assert_eq!(
            read(&mut plain).unwrap(),
            FirewallState::Unknown {
                installed: vec![FirewallProvider::Ufw],
                reason: FirewallGap::PasswordMissing,
                detail: String::new()
            }
        );
        assert!(plain.calls_of("state").is_empty());

        let mut root = Fake {
            state: UFW.to_string(),
            ..Fake::ufw()
        };
        match read(&mut root).unwrap() {
            FirewallState::Read { firewall } => {
                assert_eq!(firewall.ssh.port, 2222);
                assert_eq!(firewall.ssh.access, SshAccess::Closed);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(root.calls_of("state"), ["state 192.0.2.10"]);
        assert!(!root.committed);

        // Сбой связи остаётся ошибкой чтения.
        let mut broken = Fake {
            root_error: Some("connection lost"),
            ..Fake::ufw()
        };
        assert_eq!(read(&mut broken).unwrap_err(), "connection lost");
    }

    /// Сбой `ufw status` — это «неизвестно», а не «выключен». Если при этом
    /// работает firewalld, показан он.
    #[test]
    fn a_failed_status_is_not_a_firewall_that_is_off() {
        let surface = surface("ufw\nconnection 192.0.2.1 5000 192.0.2.2 22\n", 22);
        let failed = "MARK ufw\nversion 0.36.2\nincoming deny\nMARK ufw-rules\nMARK ufw-failed\nERROR: problem running iptables\n";
        assert_eq!(
            reading(failed, "MARK", &surface),
            Reading::Failed("ERROR: problem running iptables".to_string())
        );
        let running = format!(
            "{failed}MARK firewalld\nrunning yes\nzone public\nzones public\nMARK firewalld-runtime\npublic\n  target: default\nMARK firewalld-permanent\npublic\n  target: default\n"
        );
        assert!(matches!(
            reading(&running, "MARK", &surface),
            Reading::Read(firewall) if firewall.provider == FirewallProvider::Firewalld && firewall.enabled
        ));
    }
}
