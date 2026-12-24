//! Файрвол сервера: UFW и firewalld.
//!
//! Включение файрвола может отрезать доступ по SSH, поэтому оно идёт в три
//! шага. Сначала строится план: порт текущего SSH-соединения и правило,
//! которое надо добавить. Затем скрипт `scripts/firewall_change.sh` взводит
//! на сервере откат по сроку и включает файрвол. Наконец приложение открывает
//! новое SSH-соединение и по нему отменяет откат; если соединение не прошло,
//! файрвол выключается снова.
//!
//! Разбор вывода сервера написан чистыми функциями от строки, общение с
//! сервером спрятано за трейтом `Host`, чтобы исходы проверялись без SSH.

mod change;
mod enable;
mod host;
mod rules;
mod state;

use crate::firewall_failure::{FirewallFailure, FirewallReason};
use crate::models::{
    FirewallActionResult, FirewallEnablePlan, FirewallRuleCheck, FirewallRuleResult,
    FirewallSnapshot, FirewallState, NewFirewallRule,
};
use crate::ssh::{command_error, quote_shell, with_client};
use crate::storage::Store;
use enable::{current_ssh_port, enable, plan};
use host::{Host, SshHost};
use std::net::IpAddr;
use std::time::Duration;

/// Сколько ждать молчащий скрипт включения: `systemctl enable --now` и
/// загрузка правил могут занять заметное время.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(60);

/// Определяет установленный файрвол. `sbin` добавлен в `PATH`: у обычного
/// пользователя его там может не быть, а `ufw` лежит именно в нём.
const DETECT: &str = "PATH=$PATH:/usr/sbin:/sbin; if command -v ufw >/dev/null 2>&1; then echo ufw; elif command -v firewall-cmd >/dev/null 2>&1; then echo firewalld; fi";

/// Поддерживаемый файрвол: под этим именем его знает весь модуль.
pub(crate) use crate::models::FirewallProvider as Provider;

impl Provider {
    /// Имя, под которым файрвол знают скрипт и интерфейс.
    fn name(self) -> &'static str {
        match self {
            Self::Ufw => "ufw",
            Self::Firewalld => "firewalld",
        }
    }

    /// Разбирает ответ команды определения файрвола.
    fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "ufw" => Some(Self::Ufw),
            "firewalld" => Some(Self::Firewalld),
            _ => None,
        }
    }

    /// Команда, которой скрипт включения разрешит порт SSH. Показывается
    /// пользователю в плане и должна совпадать с `allow_ssh` в скрипте.
    fn allow_ssh_text(self, port: u16) -> String {
        match self {
            Self::Ufw => format!("ufw allow {port}/tcp"),
            Self::Firewalld => format!("firewall-offline-cmd --add-port={port}/tcp"),
        }
    }

    /// Команда выключения файрвола сейчас и при загрузке.
    fn disable_command(self) -> &'static str {
        match self {
            Self::Ufw => "ufw disable",
            Self::Firewalld => "systemctl disable --now firewalld",
        }
    }
}

/// Действие правила.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    Allow,
    Deny,
}

/// Протокол правила.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    Tcp,
    Udp,
}

impl Protocol {
    /// Имя протокола в командах файрвола.
    fn name(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        }
    }
}

/// Адрес источника правила: один адрес или сеть с длиной префикса.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Source {
    address: IpAddr,
    prefix: Option<u8>,
}

impl Source {
    /// Разбирает `203.0.113.5`, `10.0.0.0/8`, `2001:db8::/32`. Адрес проходит
    /// настоящий разбор, а не проверку набора символов: в команду попадает
    /// только то, что получилось после разбора.
    fn parse(text: &str) -> Result<Self, String> {
        let invalid = || "Source must be an IP address or CIDR".to_string();
        let (address, prefix) = match text.trim().split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text.trim(), None),
        };
        let address: IpAddr = address.parse().map_err(|_| invalid())?;
        let limit = if address.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
                Some(
                    digits
                        .parse::<u8>()
                        .ok()
                        .filter(|bits| *bits <= limit)
                        .ok_or_else(invalid)?,
                )
            }
            Some(_) => return Err(invalid()),
            None => None,
        };
        Ok(Self { address, prefix })
    }

    /// Адрес в том виде, в каком он идёт в команду.
    fn text(&self) -> String {
        match self.prefix {
            Some(prefix) => format!("{}/{prefix}", self.address),
            None => self.address.to_string(),
        }
    }

    /// Семейство адреса для правила firewalld: без него правило с адресом
    /// источника отклоняется.
    fn family(&self) -> &'static str {
        if self.address.is_ipv4() {
            "ipv4"
        } else {
            "ipv6"
        }
    }
}

/// Правило для порта, которое просит поставить пользователь.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rule {
    effect: Effect,
    port: u16,
    protocol: Protocol,
    source: Option<Source>,
    /// Пользователь отдельно подтвердил запрет на порт своего SSH-соединения.
    confirm_ssh_port: bool,
}

/// Разобранный запрос команды `firewall_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Request {
    /// Включить. `expected_ssh_port` — порт из плана, который видел
    /// пользователь: если порт соединения стал другим, включение отменяется.
    Enable {
        expected_ssh_port: Option<u16>,
    },
    Disable,
    Rule(Rule),
}

impl Request {
    /// Проверяет аргументы команды Tauri и собирает из них запрос. Ничего не
    /// выполняет: ошибка ввода возвращается до обращения к серверу.
    pub(crate) fn parse(
        action: &str,
        port: Option<u32>,
        protocol: Option<&str>,
        source: Option<&str>,
        expected_ssh_port: Option<u32>,
        confirm_ssh_port: bool,
    ) -> Result<Self, String> {
        let effect = match action {
            "enable" => {
                let expected_ssh_port = match expected_ssh_port {
                    Some(port) => Some(valid_port(port)?),
                    None => None,
                };
                return Ok(Self::Enable { expected_ssh_port });
            }
            "disable" => return Ok(Self::Disable),
            "allow" => Effect::Allow,
            "deny" => Effect::Deny,
            _ => return Err("Unsupported firewall action".to_string()),
        };
        let port = valid_port(port.unwrap_or(0))?;
        let protocol = match protocol.unwrap_or("tcp") {
            "tcp" => Protocol::Tcp,
            "udp" => Protocol::Udp,
            _ => return Err("Protocol must be TCP or UDP".to_string()),
        };
        let source = match source.map(str::trim).filter(|text| !text.is_empty()) {
            Some(text) => Some(Source::parse(text)?),
            None => None,
        };
        Ok(Self::Rule(Rule {
            effect,
            port,
            protocol,
            source,
            confirm_ssh_port,
        }))
    }
}

/// Проверяет, что число — номер порта.
fn valid_port(port: u32) -> Result<u16, String> {
    u16::try_from(port)
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| "Port must be between 1 and 65535".to_string())
}

/// Разбирает `ufw status`: включён ли файрвол и строки его правил.
fn ufw_state(status: &str) -> (bool, Vec<String>) {
    let mut lines = status.lines();
    let enabled = lines
        .next()
        .is_some_and(|line| line.trim().eq_ignore_ascii_case("Status: active"));
    (enabled, rule_lines(lines))
}

/// Разбирает `firewall-cmd --state` и `--list-all`, напечатанные подряд.
fn firewalld_state(output: &str) -> (bool, Vec<String>) {
    let mut lines = output.lines();
    let enabled = lines.next().is_some_and(|line| line.trim() == "running");
    (enabled, rule_lines(lines))
}

/// Непустые строки вывода без пробелов по краям.
fn rule_lines<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    lines
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Строит команду, которая ставит правило. Все значения к этому моменту
/// разобраны в числа и адреса; адрес всё равно идёт через `quote_shell`.
fn rule_command(provider: Provider, rule: &Rule) -> String {
    let port = rule.port;
    let protocol = rule.protocol.name();
    match (provider, &rule.source) {
        (Provider::Ufw, source) => {
            let effect = match rule.effect {
                Effect::Allow => "allow",
                Effect::Deny => "deny",
            };
            match source {
                Some(source) => format!(
                    "ufw {effect} from {} to any port {port} proto {protocol}",
                    quote_shell(&source.text())
                ),
                None => format!("ufw {effect} {port}/{protocol}"),
            }
        }
        (Provider::Firewalld, Some(source)) => {
            let verdict = match rule.effect {
                Effect::Allow => "accept",
                Effect::Deny => "drop",
            };
            let rich = format!(
                "rule family=\"{}\" source address=\"{}\" port port=\"{port}\" protocol=\"{protocol}\" {verdict}",
                source.family(),
                source.text()
            );
            format!(
                "firewall-cmd --permanent --add-rich-rule={} && firewall-cmd --reload",
                quote_shell(&rich)
            )
        }
        (Provider::Firewalld, None) => {
            // Без адреса источника firewalld не запрещает порт, а перестаёт
            // его разрешать: зона по умолчанию отклоняет всё неразрешённое.
            let verb = match rule.effect {
                Effect::Allow => "add",
                Effect::Deny => "remove",
            };
            format!(
                "firewall-cmd --permanent --{verb}-port={port}/{protocol} && firewall-cmd --reload"
            )
        }
    }
}

/// Узнаёт, какой файрвол установлен. Команда обёрнута в `sh -c`: оболочка
/// входа пользователя может не понимать синтаксис POSIX.
fn detect(host: &mut dyn Host) -> Result<Option<Provider>, String> {
    let output = host.exec(&format!("sh -c {}", quote_shell(DETECT)))?;
    if output.exit_code != 0 {
        return Err(command_error(&output));
    }
    Ok(Provider::parse(&output.stdout))
}

/// Как `detect`, но отсутствие файрвола — ошибка.
fn require_provider(host: &mut dyn Host) -> Result<Provider, String> {
    detect(host)?.ok_or_else(|| "Neither UFW nor firewalld is installed".to_string())
}

/// Читает состояние файрвола для экрана.
fn read_snapshot(host: &mut dyn Host) -> Result<FirewallSnapshot, String> {
    let Some(provider) = detect(host)? else {
        return Ok(FirewallSnapshot {
            provider: None,
            enabled: false,
            rules: vec![],
        });
    };
    let (enabled, rules) =
        match provider {
            Provider::Ufw => ufw_state(&host.root("LC_ALL=C ufw status numbered")?),
            // От имени обычного пользователя firewalld может не ответить вовсе, и
            // работающий файрвол выглядел бы выключенным. `true` в конце нужен
            // потому, что у остановленного firewalld код выхода ненулевой.
            Provider::Firewalld => firewalld_state(&host.root(
                "firewall-cmd --state 2>/dev/null; firewall-cmd --list-all 2>/dev/null; true",
            )?),
        };
    Ok(FirewallSnapshot {
        provider: Some(provider.name().to_string()),
        enabled,
        rules,
    })
}

/// Ставит правило для порта. Запрет на порт текущего SSH-соединения без
/// отдельного подтверждения не выполняется.
fn apply_rule(host: &mut dyn Host, rule: &Rule) -> Result<FirewallActionResult, String> {
    let provider = require_provider(host)?;
    if rule.effect == Effect::Deny && rule.protocol == Protocol::Tcp && !rule.confirm_ssh_port {
        let (ssh_port, _) = current_ssh_port(host)?;
        if rule.port == ssh_port {
            return Ok(FirewallActionResult::SshPortAtRisk { port: ssh_port });
        }
    }
    host.begin_commit();
    host.change(&rule_command(provider, rule))?;
    Ok(FirewallActionResult::Done)
}

/// Выполняет разобранный запрос.
fn act(host: &mut dyn Host, request: &Request) -> Result<FirewallActionResult, String> {
    match request {
        Request::Enable { expected_ssh_port } => enable(host, *expected_ssh_port),
        Request::Disable => {
            let provider = require_provider(host)?;
            host.begin_commit();
            host.change(provider.disable_command())?;
            Ok(FirewallActionResult::Done)
        }
        Request::Rule(rule) => apply_rule(host, rule),
    }
}

/// Состояние файрвола сервера: какой установлен, включён ли, его правила.
/// Для UFW нужен root.
pub fn snapshot(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<FirewallSnapshot, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        read_snapshot(&mut SshHost {
            client,
            profile,
            store,
        })
    })
}

/// Файрвол сервера для экрана: какой установлен, включён ли, его правила и
/// порт SSH-соединения. Правила читаются от root; без него состояние
/// неизвестно, и ответ говорит почему. На сервере ничего не меняет.
pub fn read(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<FirewallState, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        state::read(&mut SshHost {
            client,
            profile,
            store,
        })
    })
}

/// Проверяет правило до отправки: порт и источник. К серверу не обращается.
/// Отвечает тем, как источник запишет файрвол, или отказом `badPort` либо
/// `badSource`.
pub fn check_rule(rule: &NewFirewallRule) -> Result<FirewallRuleCheck, String> {
    change::Wanted::parse(rule)
        .map(|wanted| wanted.check())
        .map_err(FirewallFailure::into_error)
}

/// Добавляет правило для порта. Нужен root.
///
/// Запрет при включённом файрволе проверяется новым SSH-соединением и
/// отменяется, если оно не прошло. Запрет порта текущего SSH-соединения без
/// `accept_ssh_risk` не выполняется: ответ просит согласия. После начала
/// изменения отмена операции результат не скрывает.
pub fn add_rule(
    store: &Store,
    server_id: &str,
    rule: &NewFirewallRule,
    accept_ssh_risk: bool,
    operation_id: Option<&str>,
) -> Result<FirewallRuleResult, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        change::add(
            &mut SshHost {
                client,
                profile,
                store,
            },
            rule,
            accept_ssh_risk,
        )
    })
}

/// Удаляет правило, показанное на экране; `id` — его текст словами
/// файрвола. Нужен root.
///
/// Если правила на сервере уже нет, это отказ, и ничего не меняется.
/// Удаление разрешения при включённом файрволе проверяется новым
/// SSH-соединением. Без `accept_ssh_risk` не удаляется правило, без которого
/// порт SSH-соединения перестанет быть открыт.
pub fn remove_rule(
    store: &Store,
    server_id: &str,
    id: &str,
    accept_ssh_risk: bool,
    operation_id: Option<&str>,
) -> Result<FirewallRuleResult, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        change::remove(
            &mut SshHost {
                client,
                profile,
                store,
            },
            id,
            accept_ssh_risk,
        )
    })
}

/// Включает файрвол. `expected_ssh_port` — порт из плана, показанного
/// пользователю: если порт соединения стал другим, включение отменяется.
/// Нужен root.
///
/// На сервере взводится откат по сроку, а доступ подтверждается новым
/// SSH-соединением; исход может быть «выключен снова» или «не подтверждён».
pub fn enable_now(
    store: &Store,
    server_id: &str,
    expected_ssh_port: Option<u32>,
    operation_id: Option<&str>,
) -> Result<FirewallActionResult, String> {
    let expected = match expected_ssh_port {
        Some(port) => Some(
            u16::try_from(port)
                .ok()
                .filter(|port| *port != 0)
                .ok_or_else(|| FirewallFailure::new(FirewallReason::BadPort).into_error())?,
        ),
        None => None,
    };
    with_client(store, server_id, operation_id, |client, profile| {
        enable(
            &mut SshHost {
                client,
                profile,
                store,
            },
            expected,
        )
    })
}

/// Выключает файрвол сейчас и при загрузке: все порты сервера становятся
/// открытыми. Нужен root.
pub fn disable_now(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<FirewallActionResult, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        enable::disable(&mut SshHost {
            client,
            profile,
            store,
        })
    })
}

/// План включения файрвола для показа пользователю. Нужен root, на сервере
/// ничего не меняет.
pub fn enable_plan(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<FirewallEnablePlan, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        plan(&mut SshHost {
            client,
            profile,
            store,
        })
        .map(|(_, plan)| plan)
    })
}

/// Включает или выключает файрвол либо ставит правило. Нужен root.
///
/// Включение взводит на сервере откат по сроку и подтверждает доступ новым
/// SSH-соединением; исход может быть «выключен снова» или «не подтверждён».
/// После начала изменения отмена операции результат не скрывает.
pub fn action(
    store: &Store,
    server_id: &str,
    request: &Request,
    operation_id: Option<&str>,
) -> Result<FirewallActionResult, String> {
    with_client(store, server_id, operation_id, |client, profile| {
        act(
            &mut SshHost {
                client,
                profile,
                store,
            },
            request,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firewall::host::testing::{Fake, LiveHost, LIVE_ADDRESS};
    use crate::models::{
        Firewall, FirewallGap, RuleAction, RuleEffect, RuleProtocol, RuleScope, ServerProfile,
        SshAccess, SshPort, SshPortSource, UnlistedPorts,
    };
    use crate::ssh::SshClient;
    use crate::sudo::run_root_script;
    use enable::{valid_rollback_dir, ENABLE_SCRIPT};

    /// Состояние UFW читается по первой строке, правила — по остальным.
    #[test]
    fn ufw_status_gives_the_state_and_the_rules() {
        let active = "Status: active\n\n     To                         Action      From\n     --                         ------      ----\n[ 1] 22/tcp                     ALLOW IN    Anywhere\n";
        let (enabled, rules) = ufw_state(active);
        assert!(enabled);
        assert_eq!(rules.len(), 3);
        assert_eq!(
            rules[2],
            "[ 1] 22/tcp                     ALLOW IN    Anywhere"
        );
        assert_eq!(ufw_state("Status: inactive\n"), (false, vec![]));
        assert_eq!(ufw_state(""), (false, vec![]));
        assert!(!ufw_state("ERROR: You need to be root\n").0);
    }

    /// firewalld включён, только если первая строка — `running`.
    #[test]
    fn firewalld_state_needs_the_word_running() {
        let (enabled, rules) = firewalld_state("running\npublic (active)\n  services: ssh\n");
        assert!(enabled);
        assert_eq!(rules, ["public (active)", "services: ssh"]);
        assert!(!firewalld_state("not running\n").0);
        assert!(!firewalld_state("").0);
    }

    /// Адрес источника проходит настоящий разбор; всё остальное отклоняется.
    #[test]
    fn a_source_is_an_address_or_a_network() {
        assert_eq!(
            Source::parse(" 203.0.113.5 ").unwrap().text(),
            "203.0.113.5"
        );
        assert_eq!(Source::parse("10.0.0.0/8").unwrap().text(), "10.0.0.0/8");
        assert_eq!(
            Source::parse("2001:DB8::/32").unwrap().text(),
            "2001:db8::/32"
        );
        assert_eq!(Source::parse("2001:db8::1").unwrap().family(), "ipv6");
        assert_eq!(Source::parse("10.0.0.1").unwrap().family(), "ipv4");
        for bad in [
            "",
            "10.0.0.0/33",
            "2001:db8::/129",
            "10.0.0.0/",
            "10.0.0.0/8/8",
            "10.0.0/8",
            "abc",
            "10.0.0.1; reboot",
            "10.0.0.1/+8",
            "1.2.3.4' accept",
        ] {
            assert!(Source::parse(bad).is_err(), "{bad}");
        }
    }

    /// Правило для порта без адреса источника.
    fn rule(effect: Effect, port: u16, protocol: Protocol) -> Rule {
        Rule {
            effect,
            port,
            protocol,
            source: None,
            confirm_ssh_port: false,
        }
    }

    /// Команды правил для UFW и firewalld; правило firewalld с адресом
    /// источника называет семейство адреса.
    #[test]
    fn rule_commands_are_built_from_parsed_values() {
        let plain = rule(Effect::Allow, 8080, Protocol::Tcp);
        let v4 = Rule {
            source: Some(Source::parse("203.0.113.0/24").unwrap()),
            ..rule(Effect::Deny, 53, Protocol::Udp)
        };
        let v6 = Rule {
            source: Some(Source::parse("2001:db8::1").unwrap()),
            ..rule(Effect::Allow, 443, Protocol::Tcp)
        };
        assert_eq!(rule_command(Provider::Ufw, &plain), "ufw allow 8080/tcp");
        assert_eq!(
            rule_command(Provider::Ufw, &v4),
            "ufw deny from '203.0.113.0/24' to any port 53 proto udp"
        );
        assert_eq!(
            rule_command(Provider::Firewalld, &plain),
            "firewall-cmd --permanent --add-port=8080/tcp && firewall-cmd --reload"
        );
        assert_eq!(
            rule_command(
                Provider::Firewalld,
                &rule(Effect::Deny, 8080, Protocol::Tcp)
            ),
            "firewall-cmd --permanent --remove-port=8080/tcp && firewall-cmd --reload"
        );
        assert_eq!(
            rule_command(Provider::Firewalld, &v4),
            "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv4\" source address=\"203.0.113.0/24\" port port=\"53\" protocol=\"udp\" drop' && firewall-cmd --reload"
        );
        assert_eq!(
            rule_command(Provider::Firewalld, &v6),
            "firewall-cmd --permanent --add-rich-rule='rule family=\"ipv6\" source address=\"2001:db8::1\" port port=\"443\" protocol=\"tcp\" accept' && firewall-cmd --reload"
        );
    }

    /// Аргументы команды проверяются до обращения к серверу.
    #[test]
    fn a_request_is_checked_before_anything_is_sent() {
        let parse = |action, port, protocol, source| {
            Request::parse(action, port, protocol, source, None, false)
        };
        assert_eq!(parse("disable", None, None, None), Ok(Request::Disable));
        assert_eq!(
            Request::parse("enable", None, None, None, Some(2222), false),
            Ok(Request::Enable {
                expected_ssh_port: Some(2222)
            })
        );
        assert_eq!(
            parse("allow", Some(80), None, Some("  ")),
            Ok(Request::Rule(rule(Effect::Allow, 80, Protocol::Tcp)))
        );
        assert_eq!(
            parse("deny", Some(53), Some("udp"), None),
            Ok(Request::Rule(rule(Effect::Deny, 53, Protocol::Udp)))
        );
        assert!(parse("reload", None, None, None).is_err());
        assert!(parse("allow", None, None, None).is_err());
        assert!(parse("allow", Some(0), None, None).is_err());
        assert!(parse("allow", Some(65536), None, None).is_err());
        assert!(parse("allow", Some(80), Some("icmp"), None).is_err());
        assert!(parse("allow", Some(80), None, Some("example.com")).is_err());
        assert!(Request::parse("enable", None, None, None, Some(0), false).is_err());
    }

    /// Запрет на порт текущего соединения без отдельного подтверждения не
    /// выполняется; с подтверждением и для других портов — выполняется.
    #[test]
    fn denying_the_ssh_port_needs_its_own_confirmation() {
        let mut host = Fake::ufw();
        let at_risk = rule(Effect::Deny, 2222, Protocol::Tcp);
        assert_eq!(
            apply_rule(&mut host, &at_risk).unwrap(),
            FirewallActionResult::SshPortAtRisk { port: 2222 }
        );
        assert!(host.calls_of("change").is_empty());
        assert!(!host.committed);

        let confirmed = Rule {
            confirm_ssh_port: true,
            ..at_risk.clone()
        };
        assert_eq!(
            apply_rule(&mut host, &confirmed).unwrap(),
            FirewallActionResult::Done
        );
        assert_eq!(host.calls_of("change"), ["change ufw deny 2222/tcp"]);

        for other in [
            rule(Effect::Deny, 22, Protocol::Tcp),
            rule(Effect::Deny, 2222, Protocol::Udp),
            rule(Effect::Allow, 2222, Protocol::Tcp),
        ] {
            let mut host = Fake::ufw();
            assert_eq!(
                apply_rule(&mut host, &other).unwrap(),
                FirewallActionResult::Done
            );
        }
    }

    /// Отказ сервера выполнить команду — ошибка, а не успех.
    #[test]
    fn a_command_the_server_refuses_is_an_error() {
        let mut host = Fake {
            root_error: Some("ERROR: Bad port"),
            ..Fake::ufw()
        };
        let allow = Request::Rule(rule(Effect::Allow, 80, Protocol::Tcp));
        assert_eq!(act(&mut host, &allow).unwrap_err(), "ERROR: Bad port");
        assert_eq!(
            act(&mut host, &Request::Disable).unwrap_err(),
            "ERROR: Bad port"
        );
    }

    /// Выключение выполняет команду своего файрвола.
    #[test]
    fn disabling_runs_the_command_of_the_installed_firewall() {
        let mut host = Fake::ufw();
        assert_eq!(
            act(&mut host, &Request::Disable).unwrap(),
            FirewallActionResult::Done
        );
        assert_eq!(host.calls_of("change"), ["change ufw disable"]);
        let mut host = Fake {
            provider: "firewalld",
            ..Fake::ufw()
        };
        act(&mut host, &Request::Disable).unwrap();
        assert_eq!(
            host.calls_of("change"),
            ["change systemctl disable --now firewalld"]
        );
    }

    /// На сервере: включение UFW оставляет SSH доступным и подтверждается
    /// новым соединением; если новое соединение файрвол не пропускает,
    /// включение откатывается; запрет на порт SSH требует подтверждения.
    /// Всё в одном тесте: шаги меняют один и тот же файрвол.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_ufw_is_enabled_only_while_ssh_stays_reachable() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let mut host = LiveHost::connect();
        let leftovers =
            "ls -d /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-* 2>/dev/null | wc -l";
        host.sh("ufw --force reset >/dev/null 2>&1; rm -rf /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-*");

        // Снаружи сервер слушает 2224, но sshd принял соединение на 22:
        // разрешать надо порт, который видит сервер.
        let (_, first) = plan(&mut host).unwrap();
        assert_eq!(first.provider, Provider::Ufw);
        assert_eq!(first.ssh_port, 22);
        assert_eq!(first.ssh_port_source, SshPortSource::Connection);
        assert_eq!(first.rule_to_add.as_deref(), Some("ufw allow 22/tcp"));
        assert!(!read_snapshot(&mut host).unwrap().enabled);

        let enabled = act(
            &mut host,
            &Request::Enable {
                expected_ssh_port: Some(22),
            },
        )
        .unwrap();
        assert_eq!(enabled, FirewallActionResult::Done);
        assert!(read_snapshot(&mut host).unwrap().enabled);
        assert!(host.sh("ufw show added").contains("ufw allow 22/tcp"));
        assert_eq!(host.sh(leftovers), "0");
        SshClient::connect_for_tests(LIVE_ADDRESS, "root", "servmgrbox123")
            .expect("a new connection works while the firewall is on");

        // Запрет на порт соединения без подтверждения не ставится.
        let deny = Request::parse("deny", Some(22), Some("tcp"), None, None, false).unwrap();
        assert_eq!(
            act(&mut host, &deny).unwrap(),
            FirewallActionResult::SshPortAtRisk { port: 22 }
        );
        assert!(!host.sh("ufw show added").contains("deny"));

        // Правило с адресом источника доходит до сервера.
        let allow = Request::parse(
            "allow",
            Some(8080),
            Some("tcp"),
            Some("203.0.113.0/24"),
            None,
            false,
        )
        .unwrap();
        assert_eq!(act(&mut host, &allow).unwrap(), FirewallActionResult::Done);
        assert!(host
            .sh("ufw show added")
            .contains("ufw allow from 203.0.113.0/24 to any port 8080 proto tcp"));

        assert_eq!(
            act(&mut host, &Request::Disable).unwrap(),
            FirewallActionResult::Done
        );
        assert!(!read_snapshot(&mut host).unwrap().enabled);

        // SSH разрешён только чужому адресу: правило для порта есть, поэтому
        // общее не добавляется, а новое соединение файрвол не пропустит.
        host.sh("ufw --force reset >/dev/null 2>&1; ufw allow from 203.0.113.5 to any port 22 proto tcp");
        let (_, second) = plan(&mut host).unwrap();
        assert!(second.rule_exists);
        let blocked = act(
            &mut host,
            &Request::Enable {
                expected_ssh_port: Some(22),
            },
        )
        .unwrap();
        assert!(
            matches!(blocked, FirewallActionResult::RolledBack { .. }),
            "{blocked:?}"
        );
        assert!(!read_snapshot(&mut host).unwrap().enabled);
        assert!(!host.sh("ufw show added").contains("ufw allow 22/tcp"));
        assert_eq!(host.sh(leftovers), "0");
        SshClient::connect_for_tests(LIVE_ADDRESS, "root", "servmgrbox123")
            .expect("a new connection works again after the rollback");

        host.sh("ufw --force reset >/dev/null 2>&1");
    }

    /// Прочитанный файрвол сервера; тест падает, если состояние неизвестно.
    fn live_firewall(store: &Store, server_id: &str) -> Firewall {
        match read(store, server_id, None).unwrap() {
            FirewallState::Read { firewall } => *firewall,
            other => panic!("{other:?}"),
        }
    }

    /// Профиль пользователя тестового сервера с паролем sudo или без него.
    /// Ключ сервера уже записан: до этого сохранён профиль root.
    fn live_user(store: &Store, port: u16, user: &str, sudo_password: Option<&str>) -> String {
        let mut draft = serde_json::json!({
            "name": format!("{user} {sudo_password:?}"), "host": "127.0.0.1", "username": user,
            "port": port, "password": "servmgrbox123",
        });
        if let Some(password) = sudo_password {
            draft["sudoPassword"] = password.into();
        }
        store
            .save_server(&serde_json::from_value(draft).unwrap())
            .unwrap()
            .id
    }

    /// Идентификаторы правил по порядку.
    fn ids(firewall: &Firewall) -> Vec<&str> {
        firewall.rules.iter().map(|rule| rule.id.as_str()).collect()
    }

    /// На сервере с UFW: правила выключенного файрвола прочитаны; root, sudo
    /// без пароля и с паролем видят одно и то же; без пароля sudo и с
    /// неверным паролем состояние неизвестно, а не «выключен».
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_state_of_ufw_is_read_for_every_kind_of_user() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let (live, root) = crate::ssh::live_tests::fw_server();
        let sh = |command: &str| {
            with_client(&live.store, &root, None, |client, _| {
                client.exec_ok(command)
            })
            .unwrap()
        };
        sh("ufw --force reset >/dev/null 2>&1; ufw default deny incoming >/dev/null 2>&1; true");

        let empty = live_firewall(&live.store, &root);
        assert_eq!(empty.provider, Provider::Ufw);
        assert!(!empty.enabled && !empty.other && empty.rules.is_empty());
        assert_eq!(empty.unlisted, UnlistedPorts::Deny);
        // Снаружи сервер слушает 2224, но sshd принял соединение на 22.
        assert_eq!(
            empty.ssh,
            SshPort {
                port: 22,
                source: SshPortSource::Connection,
                access: SshAccess::Closed
            }
        );

        sh("ufw allow 22/tcp >/dev/null && ufw allow from 10.0.0.0/8 to any port 5432 proto tcp >/dev/null && ufw limit 2222/tcp comment 'second ssh' >/dev/null");
        let rules = [
            "allow 22/tcp",
            "allow from 10.0.0.0/8 to any port 5432 proto tcp",
            "limit 2222/tcp",
        ];
        let listed = live_firewall(&live.store, &root);
        assert!(
            !listed.enabled,
            "the rules are read while the firewall is off"
        );
        assert_eq!(ids(&listed), rules);
        assert_eq!(listed.rules[2].comment.as_deref(), Some("second ssh"));
        assert!(listed.rules[0].opens_ssh && !listed.rules[1].opens_ssh);
        assert_eq!(
            listed.ssh.access,
            SshAccess::Rules {
                ids: vec!["allow 22/tcp".to_string()]
            }
        );

        for (user, password) in [("fwadmin", None), ("fwpass", Some("servmgrbox123"))] {
            let server = live_user(&live.store, 2224, user, password);
            assert_eq!(ids(&live_firewall(&live.store, &server)), rules, "{user}");
        }
        for (password, reason) in [
            (None, FirewallGap::PasswordMissing),
            (Some("not-the-password"), FirewallGap::PasswordRejected),
        ] {
            let server = live_user(&live.store, 2224, "fwpass", password);
            match read(&live.store, &server, None).unwrap() {
                FirewallState::Unknown {
                    installed,
                    reason: found,
                    ..
                } => {
                    assert_eq!(installed, [Provider::Ufw]);
                    assert_eq!(found, reason);
                }
                other => panic!("{password:?}: {other:?}"),
            }
        }
        sh("ufw --force reset >/dev/null 2>&1; true");
    }

    /// На сервере с firewalld: остановленный читается из постоянных настроек,
    /// у работающего отмечены правила, которые есть только в одних; без прав
    /// состояние неизвестно.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_state_of_firewalld_is_read() {
        let Some((live, root, _turn)) = crate::ssh::live_tests::firewalld_server() else {
            return;
        };
        let sh = |command: &str| {
            with_client(&live.store, &root, None, |client, _| {
                client.exec_ok(command)
            })
            .unwrap()
        };
        sh("systemctl stop firewalld; rm -f /etc/firewalld/zones/*; true");

        let stopped = live_firewall(&live.store, &root);
        assert_eq!(stopped.provider, Provider::Firewalld);
        assert!(!stopped.enabled);
        assert_eq!(stopped.unlisted, UnlistedPorts::Deny);
        assert_eq!(stopped.zone.as_ref().unwrap().name, "public");
        assert_eq!(ids(&stopped), ["service dhcpv6-client", "service ssh"]);
        assert!(stopped
            .rules
            .iter()
            .all(|rule| rule.parsed && rule.scope == RuleScope::Both));
        assert_eq!(
            stopped.ssh.access,
            SshAccess::Rules {
                ids: vec!["service ssh".to_string()]
            }
        );

        sh("systemctl start firewalld && firewall-cmd --add-port=9090/tcp && firewall-cmd --permanent --add-port=7000/tcp && firewall-cmd --add-rich-rule='rule port port=\"8081\" protocol=\"tcp\" reject'");
        let running = live_firewall(&live.store, &root);
        assert!(running.enabled);
        let scopes: Vec<(&str, RuleScope)> = running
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
                (
                    "rule port port=\"8081\" protocol=\"tcp\" reject",
                    RuleScope::Runtime
                ),
                ("port 7000/tcp", RuleScope::Permanent),
            ]
        );
        assert_eq!(running.rules[3].action, RuleAction::Reject);
        assert!(running.rules[3].parsed);

        let admin = live_user(&live.store, 2227, "fwadmin", None);
        assert_eq!(ids(&live_firewall(&live.store, &admin)).len(), 5);
        let plain = live_user(&live.store, 2227, "plain", None);
        match read(&live.store, &plain, None).unwrap() {
            FirewallState::Unknown { installed, .. } => {
                assert_eq!(installed, [Provider::Firewalld]);
            }
            other => panic!("a user without rights: {other:?}"),
        }
        sh("systemctl stop firewalld; rm -f /etc/firewalld/zones/*; true");
    }

    /// Правило из формы.
    fn new_rule(effect: RuleEffect, port: u32, source: Option<&str>) -> NewFirewallRule {
        NewFirewallRule {
            effect,
            port,
            protocol: RuleProtocol::Tcp,
            source: source.map(str::to_string),
        }
    }

    /// Правило добавлено или удалено.
    fn is_done(result: &FirewallRuleResult) -> bool {
        matches!(result, FirewallRuleResult::Done { .. })
    }

    /// На сервере с UFW: разрешение, повтор, запрет, который встаёт первым,
    /// запрет поверх такого же разрешения; запрет порта SSH и удаление
    /// правила SSH требуют согласия и откатываются, когда новое соединение
    /// не проходит; удаление одного из двух правил SSH проходит.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_ufw_rules_are_changed_and_rolled_back() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let (live, root) = crate::ssh::live_tests::fw_server();
        let store = &live.store;
        let sh = |command: &str| {
            with_client(store, &root, None, |client, _| client.exec_ok(command))
                .unwrap()
                .trim()
                .to_string()
        };
        let added = || sh("ufw show added | sed 1d | tr '\\n' ';'");
        let leftovers =
            "ls -d /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-* 2>/dev/null | wc -l";
        sh("ufw --force reset >/dev/null 2>&1; rm -rf /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-*; ufw default deny incoming >/dev/null 2>&1; true");
        assert_eq!(
            enable_now(store, &root, Some(22), None).unwrap(),
            FirewallActionResult::Done
        );
        assert_eq!(added(), "ufw allow 22/tcp;");

        // Разрешение и его повтор.
        let allow = new_rule(RuleEffect::Allow, 8080, None);
        assert_eq!(
            add_rule(store, &root, &allow, false, None).unwrap(),
            FirewallRuleResult::Done {
                id: Some("allow 8080/tcp".to_string()),
                shadowed: false
            }
        );
        assert_eq!(
            add_rule(store, &root, &allow, false, None).unwrap(),
            FirewallRuleResult::AlreadyPresent {
                id: "allow 8080/tcp".to_string()
            }
        );
        // Запрет для адреса встаёт выше общего разрешения.
        let deny_one = new_rule(RuleEffect::Deny, 8080, Some("203.0.113.9"));
        assert!(is_done(
            &add_rule(store, &root, &deny_one, false, None).unwrap()
        ));
        assert_eq!(
            added(),
            "ufw deny from 203.0.113.9 to any port 8080 proto tcp;ufw allow 22/tcp;ufw allow 8080/tcp;"
        );
        // Запрет поверх такого же разрешения его заменяет и тоже стоит первым.
        let deny = new_rule(RuleEffect::Deny, 8080, None);
        assert!(is_done(
            &add_rule(store, &root, &deny, false, None).unwrap()
        ));
        assert_eq!(
            added(),
            "ufw deny 8080/tcp;ufw deny from 203.0.113.9 to any port 8080 proto tcp;ufw allow 22/tcp;"
        );
        assert_eq!(sh(leftovers), "0");

        // Запрет порта SSH: без согласия ничего не меняется, с согласием
        // изменение отменяется, потому что новое соединение не проходит.
        let before = added();
        let deny_ssh = new_rule(RuleEffect::Deny, 22, None);
        assert_eq!(
            add_rule(store, &root, &deny_ssh, false, None).unwrap(),
            FirewallRuleResult::NeedsConsent { ssh_port: 22 }
        );
        assert_eq!(added(), before);
        let rolled = add_rule(store, &root, &deny_ssh, true, None).unwrap();
        assert!(
            matches!(rolled, FirewallRuleResult::RolledBack { .. }),
            "{rolled:?}"
        );
        assert_eq!(added(), before, "the rules are back in their order");
        assert_eq!(sh("ufw status | head -n 1"), "Status: active");
        assert_eq!(sh(leftovers), "0");

        // Удаление единственного правила SSH: то же самое.
        assert_eq!(
            remove_rule(store, &root, "allow 22/tcp", false, None).unwrap(),
            FirewallRuleResult::NeedsConsent { ssh_port: 22 }
        );
        let rolled = remove_rule(store, &root, "allow 22/tcp", true, None).unwrap();
        assert!(
            matches!(rolled, FirewallRuleResult::RolledBack { .. }),
            "{rolled:?}"
        );
        assert_eq!(added(), before);

        // Порт открыт ещё одним правилом: согласия не нужно, новое
        // соединение проходит, правило удалено.
        sh("ufw allow 22 >/dev/null");
        assert!(is_done(
            &remove_rule(store, &root, "allow 22/tcp", false, None).unwrap()
        ));
        assert!(!added().contains("ufw allow 22/tcp;"));
        // Правила уже нет: это отказ, а не успех.
        let error = remove_rule(store, &root, "allow 22/tcp", true, None).unwrap_err();
        assert_eq!(
            FirewallFailure::parse(&error).expect(&error).reason,
            FirewallReason::Changed
        );
        // Удаление запрета и запрет через sudo с паролем и без.
        assert!(is_done(
            &remove_rule(store, &root, "deny 8080/tcp", false, None).unwrap()
        ));
        for (user, password, port) in [
            ("fwadmin", None, 9091),
            ("fwpass", Some("servmgrbox123"), 9092),
        ] {
            let server = live_user(store, 2224, user, password);
            let result = add_rule(
                store,
                &server,
                &new_rule(RuleEffect::Deny, port, None),
                false,
                None,
            );
            assert!(is_done(&result.clone().unwrap()), "{user}: {result:?}");
            assert!(
                added().starts_with(&format!("ufw deny {port}/tcp;")),
                "{user}"
            );
        }
        assert_eq!(sh(leftovers), "0");

        assert_eq!(
            disable_now(store, &root, None).unwrap(),
            FirewallActionResult::Done
        );
        assert!(!live_firewall(store, &root).enabled);
        sh("ufw --force reset >/dev/null 2>&1; true");
    }

    /// На сервере с firewalld: включение, правило в обеих настройках без
    /// перезагрузки, запрет порта службы отдельным правилом, откат запрета
    /// порта SSH и удаления службы `ssh`, удаление правила там, где оно есть.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_firewalld_rules_are_changed_and_rolled_back() {
        let Some((live, root, _turn)) = crate::ssh::live_tests::firewalld_server() else {
            return;
        };
        let store = &live.store;
        let sh = |command: &str| {
            with_client(store, &root, None, |client, _| client.exec_ok(command))
                .unwrap()
                .trim()
                .to_string()
        };
        sh("systemctl stop firewalld; rm -f /etc/firewalld/zones/*; rm -rf /run/servmgrbox-firewall-*; true");

        // Порт 22 уже открыт службой ssh: правило не добавляется.
        let plan = enable_plan(store, &root, None).unwrap();
        assert_eq!(
            (plan.provider, plan.ssh_port, plan.rule_exists),
            (Provider::Firewalld, 22, true)
        );
        assert_eq!(
            enable_now(store, &root, Some(22), None).unwrap(),
            FirewallActionResult::Done
        );
        assert_eq!(sh("firewall-cmd --state"), "running");

        // Чужое правило только в работающих настройках переживает наши.
        sh("firewall-cmd --add-port=9090/tcp");
        let allow = new_rule(RuleEffect::Allow, 8080, None);
        assert_eq!(
            add_rule(store, &root, &allow, false, None).unwrap(),
            FirewallRuleResult::Done {
                id: Some("port 8080/tcp".to_string()),
                shadowed: false
            }
        );
        assert_eq!(
            sh("firewall-cmd --list-ports | tr ' ' '\\n' | sort | tr '\\n' ' '"),
            "8080/tcp 9090/tcp"
        );
        assert_eq!(sh("firewall-cmd --permanent --list-ports"), "8080/tcp");
        assert!(matches!(
            add_rule(store, &root, &allow, false, None).unwrap(),
            FirewallRuleResult::AlreadyPresent { .. }
        ));

        // Разрешение для адреса — rich rule с семейством адреса.
        let from = new_rule(RuleEffect::Allow, 5432, Some("10.1.2.3/8"));
        let accept =
            "rule family=\"ipv4\" source address=\"10.0.0.0/8\" port port=\"5432\" protocol=\"tcp\" accept";
        assert_eq!(
            add_rule(store, &root, &from, false, None).unwrap(),
            FirewallRuleResult::Done {
                id: Some(accept.to_string()),
                shadowed: false
            }
        );
        // Запрет открытого порта — отдельное правило в обеих настройках.
        let drop = "rule port port=\"8080\" protocol=\"tcp\" drop";
        assert_eq!(
            add_rule(
                store,
                &root,
                &new_rule(RuleEffect::Deny, 8080, None),
                false,
                None
            )
            .unwrap(),
            FirewallRuleResult::Done {
                id: Some(drop.to_string()),
                shadowed: false
            }
        );
        assert!(sh("firewall-cmd --list-rich-rules").contains(drop));
        assert!(sh("firewall-cmd --permanent --list-rich-rules").contains(drop));
        assert_eq!(
            sh("firewall-cmd --list-ports | tr ' ' '\\n' | sort | tr '\\n' ' '"),
            "8080/tcp 9090/tcp"
        );

        // Запрет порта SSH и удаление службы ssh: согласие и откат.
        let deny_ssh = new_rule(RuleEffect::Deny, 22, None);
        assert_eq!(
            add_rule(store, &root, &deny_ssh, false, None).unwrap(),
            FirewallRuleResult::NeedsConsent { ssh_port: 22 }
        );
        let rolled = add_rule(store, &root, &deny_ssh, true, None).unwrap();
        assert!(
            matches!(rolled, FirewallRuleResult::RolledBack { .. }),
            "{rolled:?}"
        );
        let rich = sh("firewall-cmd --list-rich-rules; firewall-cmd --permanent --list-rich-rules");
        assert!(!rich.contains("port=\"22\""), "{rich}");
        assert_eq!(
            remove_rule(store, &root, "service ssh", false, None).unwrap(),
            FirewallRuleResult::NeedsConsent { ssh_port: 22 }
        );
        let rolled = remove_rule(store, &root, "service ssh", true, None).unwrap();
        assert!(
            matches!(rolled, FirewallRuleResult::RolledBack { .. }),
            "{rolled:?}"
        );
        assert!(sh("firewall-cmd --list-services").contains("ssh"));
        assert!(sh("firewall-cmd --permanent --list-services").contains("ssh"));
        assert_eq!(
            sh("ls -d /run/servmgrbox-firewall-* 2>/dev/null | wc -l"),
            "0"
        );

        // Удаление: правило только в работающих настройках, разрешение в
        // обеих (под откатом, соединение проходит) и запрет.
        assert!(is_done(
            &remove_rule(store, &root, "port 9090/tcp", false, None).unwrap()
        ));
        assert!(is_done(
            &remove_rule(store, &root, "port 8080/tcp", false, None).unwrap()
        ));
        assert_eq!(
            sh("firewall-cmd --list-ports; firewall-cmd --permanent --list-ports"),
            ""
        );
        assert!(is_done(
            &remove_rule(store, &root, drop, false, None).unwrap()
        ));
        let left = live_firewall(store, &root);
        assert_eq!(ids(&left), ["service dhcpv6-client", "service ssh", accept]);
        assert!(left.rules.iter().all(|rule| rule.scope == RuleScope::Both));

        // Через sudo без пароля: скрипт и подтверждение новым соединением.
        let admin = live_user(store, 2227, "fwadmin", None);
        assert!(is_done(
            &add_rule(
                store,
                &admin,
                &new_rule(RuleEffect::Deny, 9093, None),
                false,
                None
            )
            .unwrap()
        ));

        assert_eq!(
            disable_now(store, &root, None).unwrap(),
            FirewallActionResult::Done
        );
        assert!(!live_firewall(store, &root).enabled);
        sh("systemctl stop firewalld; rm -f /etc/firewalld/zones/*; true");
    }

    /// Хранилище и профиль пользователя тестового сервера. Пароль sudo
    /// кладётся в хранилище секретов, как это делает приложение.
    fn live_account(
        user: &str,
        sudo_password: Option<&str>,
    ) -> (Store, ServerProfile, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("servmgrbox-test-{}", uuid::Uuid::new_v4()));
        let store = Store::open(&dir.join("servmgrbox.db"), &dir.join("vault.bin")).unwrap();
        let mut draft = serde_json::json!({
            "name": user, "host": "127.0.0.1", "username": user, "port": 2224,
        });
        if let Some(password) = sudo_password {
            store
                .unlock_credentials("master-password-for-tests")
                .unwrap();
            draft["sudoPassword"] = password.into();
        }
        let profile = store
            .save_server(&serde_json::from_value(draft).unwrap())
            .unwrap();
        (store, profile, dir)
    }

    /// На сервере: скрипт включения работает через sudo без пароля и с
    /// паролем, а откат по сроку переживает завершение sudo, запущенного с
    /// псевдотерминалом (`use_pty`): именно тогда sudo рассылает SIGHUP.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_rollback_survives_sudo_and_fires_without_the_app() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let mut root = LiveHost::connect();
        assert!(root
            .sh("cat /etc/sudoers.d/servmgrbox-test")
            .contains("use_pty"));
        let state = "ufw status | head -n 1";
        let leftovers =
            "ls -d /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-* 2>/dev/null | wc -l";

        for (user, sudo_password) in [("fwadmin", None), ("fwpass", Some("servmgrbox123"))] {
            root.sh("ufw --force reset >/dev/null 2>&1");
            let (store, profile, dir) = live_account(user, sudo_password);
            let mut client =
                SshClient::connect_for_tests(LIVE_ADDRESS, user, "servmgrbox123").unwrap();
            let mut run = |arguments: &[&str]| {
                run_root_script(
                    &mut client,
                    &profile,
                    &store,
                    ENABLE_SCRIPT,
                    arguments,
                    SCRIPT_TIMEOUT,
                )
                .unwrap()
            };

            // Без подтверждения: сервер выключает файрвол сам, хотя sudo и
            // скрипт давно завершились.
            let armed = run(&["enable", "ufw", "22", "yes", "4"]);
            assert_eq!(armed.exit_code, 0, "{user}: {}", armed.stderr);
            assert!(
                armed.stdout.starts_with("armed "),
                "{user}: {}",
                armed.stdout
            );
            assert_eq!(root.sh(state), "Status: active", "{user}");
            std::thread::sleep(Duration::from_secs(8));
            assert_eq!(root.sh(state), "Status: inactive", "{user}");
            assert_eq!(root.sh(leftovers), "0", "{user}");

            // С подтверждением файрвол остаётся включённым и после срока.
            let armed = run(&["enable", "ufw", "22", "yes", "4"]);
            let rollback_dir = armed
                .stdout
                .trim()
                .strip_prefix("armed ")
                .unwrap()
                .to_string();
            assert!(valid_rollback_dir(&rollback_dir), "{rollback_dir}");
            let confirmed = run(&["confirm", &rollback_dir]);
            assert_eq!(
                (confirmed.exit_code, confirmed.stdout.trim()),
                (0, "confirmed"),
                "{user}"
            );
            std::thread::sleep(Duration::from_secs(6));
            assert_eq!(root.sh(state), "Status: active", "{user}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        // Неверный пароль sudo — ошибка, а не молчаливый отказ.
        let (store, profile, dir) = live_account("fwpass", Some("not-the-password"));
        let mut client =
            SshClient::connect_for_tests(LIVE_ADDRESS, "fwpass", "servmgrbox123").unwrap();
        let refused = run_root_script(
            &mut client,
            &profile,
            &store,
            ENABLE_SCRIPT,
            &["enable", "ufw", "22", "yes", "4"],
            SCRIPT_TIMEOUT,
        );
        assert!(
            refused
                .err()
                .is_some_and(|error| error.contains("sudo password was rejected")),
            "a wrong sudo password is reported"
        );
        let _ = std::fs::remove_dir_all(&dir);

        root.sh("ufw --force reset >/dev/null 2>&1");
    }
}
