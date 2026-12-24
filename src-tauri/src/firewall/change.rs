//! Изменение правил файрвола: добавление и удаление.
//!
//! Команда на сервере выполняется один раз. До неё читается состояние: по
//! нему решается, есть ли уже такое правило, нужно ли отдельное согласие и
//! может ли изменение сузить доступ. После неё состояние читается заново, и
//! успех объявляется, только если изменение в нём есть.
//!
//! Запрет и удаление разрешения могут отрезать приложение от сервера. При
//! включённом файрволе они идут через `scripts/firewall_change.sh`: скрипт
//! взводит откат по сроку, приложение открывает новое SSH-соединение и по
//! нему откат отменяет, иначе прежние правила возвращаются. Деление — по
//! виду действия, а не по номеру порта: ошибка в разборе правила не может
//! оставить сервер без доступа.

use super::enable::{valid_rollback_dir, verify, Undo, ROLLBACK_SECONDS};
use super::host::Host;
use super::rules::{is_shadowed, ssh_access, words, Network};
use super::state::current;
use super::Provider;
use crate::firewall_failure::{FirewallFailure, FirewallReason};
use crate::models::{
    Firewall, FirewallActionResult, FirewallRule, FirewallRuleCheck, FirewallRuleResult,
    NewFirewallRule, RuleAction, RuleDirection, RuleEffect, RuleProtocol, RuleScope, SshAccess,
};
use crate::ssh::quote_shell;

/// Правило, которое просит поставить пользователь, после проверки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wanted {
    deny: bool,
    port: u16,
    protocol: &'static str,
    source: Option<Network>,
}

impl Wanted {
    /// Проверяет порт и источник. На сервер не обращается: ошибка ввода
    /// возвращается раньше любой команды.
    pub(super) fn parse(rule: &NewFirewallRule) -> Result<Self, FirewallFailure> {
        let port = u16::try_from(rule.port)
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| FirewallFailure::new(FirewallReason::BadPort))?;
        let source = match rule
            .source
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            Some(text) => Some(
                Network::parse(text)
                    .ok_or_else(|| FirewallFailure::new(FirewallReason::BadSource))?,
            ),
            None => None,
        };
        Ok(Self {
            deny: rule.effect == RuleEffect::Deny,
            port,
            protocol: match rule.protocol {
                RuleProtocol::Tcp => "tcp",
                RuleProtocol::Udp => "udp",
            },
            // «Все адреса» файрвол запишет правилом без источника.
            source: source.filter(|source| !source.is_everything()),
        })
    }

    /// Что о правиле показать в форме до отправки.
    pub(super) fn check(&self) -> FirewallRuleCheck {
        FirewallRuleCheck {
            source: self.source.map(|source| source.text()),
        }
    }

    /// То же ли это правило с точностью до действия: входящее, тот же порт,
    /// протокол и источник, без интерфейса и адреса сервера.
    fn same_place(&self, rule: &FirewallRule) -> bool {
        rule.parsed
            && rule.direction == RuleDirection::In
            && rule.interface.is_none()
            && rule.destination.is_none()
            && rule.service.is_none()
            && rule.ports.as_deref() == Some(self.port.to_string().as_str())
            && rule.protocol == self.protocol
            && rule.source.as_deref().and_then(Network::parse) == self.source
            // Источник, который не разобрался, источнику правила не равен.
            && rule.source.is_some() == self.source.is_some()
    }

    /// Это правило уже записано.
    fn is(&self, rule: &FirewallRule) -> bool {
        let action = if self.deny {
            RuleAction::Deny
        } else {
            RuleAction::Allow
        };
        rule.action == action && self.same_place(rule)
    }

    /// Слова правила для UFW: короткая запись без источника, полная с ним.
    fn ufw_words(&self) -> Vec<String> {
        let effect = if self.deny { "deny" } else { "allow" };
        match self.source {
            Some(source) => [
                effect,
                "from",
                &source.text(),
                "to",
                "any",
                "port",
                &self.port.to_string(),
                "proto",
                self.protocol,
            ]
            .map(str::to_string)
            .to_vec(),
            None => vec![
                effect.to_string(),
                format!("{}/{}", self.port, self.protocol),
            ],
        }
    }

    /// Правило для firewalld: порт в списке зоны или rich rule. Запрет —
    /// всегда rich rule: он сильнее разрешений зоны, а убрать порт из списка
    /// значит не запретить его, а перестать разрешать.
    fn firewalld_item(&self) -> (&'static str, String) {
        if !self.deny && self.source.is_none() {
            return ("port", format!("{}/{}", self.port, self.protocol));
        }
        let source = self
            .source
            .map(|source| {
                format!(
                    "family=\"{}\" source address=\"{}\" ",
                    source.family(),
                    source.text()
                )
            })
            .unwrap_or_default();
        let verdict = if self.deny { "drop" } else { "accept" };
        (
            "rich-rule",
            format!(
                "rule {source}port port=\"{}\" protocol=\"{}\" {verdict}",
                self.port, self.protocol
            ),
        )
    }
}

/// Одно изменение правил, готовое к выполнению.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// Команды `ufw` по порядку; у каждой свои слова.
    Ufw(Vec<Vec<String>>),
    /// Правка зоны firewalld: `--add-port=8080/tcp`.
    Firewalld {
        zone: String,
        verb: &'static str,
        kind: &'static str,
        value: String,
        /// Править работающие настройки.
        runtime: bool,
        /// Править постоянные настройки.
        permanent: bool,
    },
}

/// Чем закончилось выполнение шага.
#[derive(Debug, PartialEq, Eq)]
enum Applied {
    Done,
    RolledBack(String),
    Unverified(String),
    RuntimeOnly(String),
}

/// Отказ с причиной в виде ошибки бэкенда.
fn refuse<T>(failure: FirewallFailure) -> Result<T, String> {
    Err(failure.into_error())
}

/// Имя зоны firewalld из прочитанного состояния. Оно пришло с сервера и
/// уходит в команду, поэтому пропускаются только знаки, из которых имена зон
/// состоят.
fn zone_of(firewall: &Firewall) -> Result<String, String> {
    let name = firewall
        .zone
        .as_ref()
        .map(|zone| zone.name.as_str())
        .unwrap_or_default();
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return refuse(FirewallFailure::about(
            FirewallReason::Unreadable,
            "",
            &format!("unexpected zone name: {name}"),
        ));
    }
    Ok(name.to_string())
}

/// Правила, которые действуют сейчас или начнут действовать при включении.
fn acting(firewall: &Firewall) -> Vec<&FirewallRule> {
    firewall
        .rules
        .iter()
        .filter(|rule| !(firewall.enabled && rule.scope == RuleScope::Permanent))
        .collect()
}

/// Команда для firewalld, которая правит зону одной программой.
fn firewalld_command(program: &str, zone: &str, verb: &str, kind: &str, value: &str) -> String {
    format!(
        "{program} --zone={zone} {}",
        quote_shell(&format!("--{verb}-{kind}={value}"))
    )
}

/// Выполняет шаг напрямую, без отката: изменение доступ не сужает или
/// файрвол выключен.
fn run_plainly(host: &mut dyn Host, enabled: bool, step: &Step) -> Result<(), String> {
    let command = match step {
        Step::Ufw(commands) => commands
            .iter()
            .map(|words| {
                let quoted: Vec<String> = words.iter().map(|word| quote_shell(word)).collect();
                format!("ufw {}", quoted.join(" "))
            })
            .collect::<Vec<_>>()
            .join(" && "),
        Step::Firewalld {
            zone,
            verb,
            kind,
            value,
            runtime,
            permanent,
        } => {
            let mut commands = Vec::new();
            if !enabled {
                // Остановленный firewalld правится через свои файлы.
                commands.push(firewalld_command(
                    "firewall-offline-cmd",
                    zone,
                    verb,
                    kind,
                    value,
                ));
            } else {
                if *runtime {
                    commands.push(firewalld_command("firewall-cmd", zone, verb, kind, value));
                }
                if *permanent {
                    commands.push(firewalld_command(
                        "firewall-cmd --permanent",
                        zone,
                        verb,
                        kind,
                        value,
                    ));
                }
            }
            commands.join(" && ")
        }
    };
    host.begin_commit();
    let output = host.run(&command)?;
    if output.exit_code != 0 {
        return refuse(FirewallFailure::about(
            FirewallReason::Rejected,
            "",
            &format!("{}\n{}", output.stderr, output.stdout),
        ));
    }
    Ok(())
}

/// Выполняет шаг с откатом по сроку и подтверждает его новым соединением.
fn run_guarded(host: &mut dyn Host, provider: Provider, step: &Step) -> Result<Applied, String> {
    let seconds = ROLLBACK_SECONDS.to_string();
    let mut arguments = vec!["rule".to_string(), provider.name().to_string(), seconds];
    let mut later = None;
    match step {
        Step::Ufw(commands) => {
            for words in commands {
                arguments.push(words.len().to_string());
                arguments.extend(words.iter().cloned());
            }
        }
        Step::Firewalld {
            zone,
            verb,
            kind,
            value,
            permanent,
            ..
        } => {
            arguments.extend([
                zone.clone(),
                verb.to_string(),
                kind.to_string(),
                value.clone(),
            ]);
            if *permanent {
                later = Some(firewalld_command(
                    "firewall-cmd --permanent",
                    zone,
                    verb,
                    kind,
                    value,
                ));
            }
        }
    }
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    host.begin_commit();
    let output = match host.script(&arguments) {
        Ok(output) => output,
        // Связь оборвалась, пока скрипт работал. Изменилось ли правило,
        // неизвестно; если изменилось, откат взведён.
        Err(error) => return Ok(Applied::Unverified(crate::ssh::error_text(&error))),
    };
    let answer = output.stdout.trim();
    let outcome = match output.exit_code {
        0 => match answer
            .strip_prefix("armed ")
            .filter(|dir| valid_rollback_dir(dir))
        {
            Some(dir) => verify(host, provider, dir, Undo::Rule),
            None => {
                return Ok(Applied::Unverified(
                    "The server gave an unexpected answer after changing the rule".to_string(),
                ));
            }
        },
        12 | 13 => {
            return refuse(FirewallFailure::about(
                FirewallReason::RollbackUnavailable,
                "",
                &output.stderr,
            ));
        }
        16 => {
            return refuse(FirewallFailure::about(
                FirewallReason::Rejected,
                "",
                &output.stderr,
            ));
        }
        // Так завершаются sudo и оболочка, когда скрипт не запустился; сам
        // скрипт этих кодов не возвращает.
        1 | 126 | 127 => {
            return refuse(FirewallFailure::about(
                FirewallReason::NotStarted,
                "",
                &output.stderr,
            ));
        }
        status => {
            return Ok(Applied::Unverified(format!(
                "The script stopped with status {status}"
            )));
        }
    };
    match outcome {
        FirewallActionResult::Done => {}
        FirewallActionResult::RolledBack { reason } => return Ok(Applied::RolledBack(reason)),
        FirewallActionResult::Unverified { reason, .. } => return Ok(Applied::Unverified(reason)),
        // Проверка соединением других ответов не даёт.
        FirewallActionResult::AlreadyEnabled | FirewallActionResult::SshPortAtRisk { .. } => {}
    }
    // Доступ подтверждён: правило firewalld записывается в постоянные
    // настройки. Работающие уже изменены, и это не отменяется.
    if let Some(command) = later {
        match host.run(&command) {
            Ok(output) if output.exit_code == 0 => {}
            Ok(output) => {
                return Ok(Applied::RuntimeOnly(crate::ssh::sanitize_remote_message(
                    output.stderr.trim(),
                )));
            }
            Err(error) => return Ok(Applied::RuntimeOnly(crate::ssh::error_text(&error))),
        }
    }
    Ok(Applied::Done)
}

/// Выполняет шаг: с проверкой соединением, если он может сузить доступ к
/// включённому файрволу, иначе напрямую.
fn apply(
    host: &mut dyn Host,
    firewall: &Firewall,
    step: &Step,
    narrows: bool,
) -> Result<Applied, String> {
    let live = match step {
        Step::Ufw(_) => true,
        Step::Firewalld { runtime, .. } => *runtime,
    };
    if firewall.enabled && narrows && live {
        return run_guarded(host, firewall.provider, step);
    }
    run_plainly(host, firewall.enabled, step).map(|()| Applied::Done)
}

/// Исход шага, после которого правила на сервере прежние или неизвестны:
/// читать их заново и искать изменение незачем.
fn interrupted(applied: &Applied) -> Option<FirewallRuleResult> {
    match applied {
        Applied::RolledBack(reason) => Some(FirewallRuleResult::RolledBack {
            reason: reason.clone(),
        }),
        Applied::Unverified(reason) => Some(FirewallRuleResult::Unverified {
            reason: reason.clone(),
            rollback_seconds: ROLLBACK_SECONDS,
        }),
        Applied::Done | Applied::RuntimeOnly(_) => None,
    }
}

/// Добавляет правило для порта. `accept_ssh_risk` — отдельное согласие на
/// запрет порта текущего SSH-соединения.
pub(super) fn add(
    host: &mut dyn Host,
    rule: &NewFirewallRule,
    accept_ssh_risk: bool,
) -> Result<FirewallRuleResult, String> {
    let wanted = Wanted::parse(rule).map_err(FirewallFailure::into_error)?;
    let firewall = current(host)?;
    if let Some(existing) = acting(&firewall).into_iter().find(|rule| wanted.is(rule)) {
        return Ok(FirewallRuleResult::AlreadyPresent {
            id: existing.id.clone(),
        });
    }
    if wanted.deny
        && wanted.protocol == "tcp"
        && wanted.port == firewall.ssh.port
        && !accept_ssh_risk
    {
        return Ok(FirewallRuleResult::NeedsConsent {
            ssh_port: firewall.ssh.port,
        });
    }
    let step = match firewall.provider {
        Provider::Ufw => {
            let mut commands = Vec::new();
            let mut insert = wanted.ufw_words();
            if wanted.deny {
                // `ufw prepend` не заменяет правило с тем же портом и
                // источником, а молча оставляет его: сначала оно удаляется.
                for twin in firewall.rules.iter().filter(|rule| wanted.same_place(rule)) {
                    let Some(mut words) = words(&twin.id) else {
                        continue;
                    };
                    words.insert(0, "delete".to_string());
                    commands.push(words);
                }
                insert.insert(0, "prepend".to_string());
            }
            commands.push(insert);
            Step::Ufw(commands)
        }
        Provider::Firewalld => {
            let (kind, value) = wanted.firewalld_item();
            Step::Firewalld {
                zone: zone_of(&firewall)?,
                verb: "add",
                kind,
                value,
                runtime: firewall.enabled,
                permanent: true,
            }
        }
    };
    let applied = apply(host, &firewall, &step, wanted.deny)?;
    if let Some(result) = interrupted(&applied) {
        return Ok(result);
    }
    let after = current(host)?;
    let rules = acting(&after);
    let Some(added) = rules.iter().find(|rule| wanted.is(rule)) else {
        return refuse(FirewallFailure::about(FirewallReason::NotApplied, "", ""));
    };
    if let Applied::RuntimeOnly(detail) = applied {
        return Ok(FirewallRuleResult::RuntimeOnly { detail });
    }
    Ok(FirewallRuleResult::Done {
        id: Some(added.id.clone()),
        shadowed: !wanted.deny
            && is_shadowed(
                after.provider,
                &rules,
                &added.id,
                wanted.port,
                wanted.protocol,
            ),
    })
}

/// Останется ли порт SSH-соединения открытым без этого правила.
fn ssh_stays_open(firewall: &Firewall, removed: &FirewallRule) -> bool {
    let left: Vec<&FirewallRule> = acting(firewall)
        .into_iter()
        .filter(|rule| rule.id != removed.id)
        .collect();
    matches!(
        ssh_access(
            firewall.provider,
            &left,
            firewall.unlisted,
            firewall.ssh.port
        ),
        SshAccess::Rules { .. } | SshAccess::Policy
    )
}

/// Удаляет правило, показанное на экране. `id` — его текст словами файрвола;
/// если такого правила на сервере уже нет, ничего не меняется.
/// `accept_ssh_risk` — отдельное согласие на удаление правила, без которого
/// порт SSH-соединения перестанет быть открыт.
pub(super) fn remove(
    host: &mut dyn Host,
    id: &str,
    accept_ssh_risk: bool,
) -> Result<FirewallRuleResult, String> {
    let firewall = current(host)?;
    let Some(rule) = firewall.rules.iter().find(|rule| rule.id == id) else {
        return refuse(FirewallFailure::about(FirewallReason::Changed, id, ""));
    };
    if !rule.removable {
        return refuse(FirewallFailure::about(FirewallReason::NotRemovable, id, ""));
    }
    // О неразобранном правиле неизвестно, что оно открывает.
    let risky = !rule.parsed || (rule.opens_ssh && !ssh_stays_open(&firewall, rule));
    if risky && !accept_ssh_risk {
        return Ok(FirewallRuleResult::NeedsConsent {
            ssh_port: firewall.ssh.port,
        });
    }
    let step = match firewall.provider {
        Provider::Ufw => {
            let Some(mut words) = words(&rule.id) else {
                return refuse(FirewallFailure::about(FirewallReason::NotRemovable, id, ""));
            };
            words.insert(0, "delete".to_string());
            Step::Ufw(vec![words])
        }
        Provider::Firewalld => {
            let (kind, value) = match rule.id.split_once(' ') {
                Some(("service", name)) => ("service", name.to_string()),
                Some(("port", port)) => ("port", port.to_string()),
                Some(("rule", _)) => ("rich-rule", rule.id.clone()),
                _ => return refuse(FirewallFailure::about(FirewallReason::NotRemovable, id, "")),
            };
            Step::Firewalld {
                zone: zone_of(&firewall)?,
                verb: "remove",
                kind,
                value,
                runtime: firewall.enabled && rule.scope != RuleScope::Permanent,
                permanent: !firewall.enabled || rule.scope != RuleScope::Runtime,
            }
        }
    };
    // Удаление запрета доступ не сужает; о неразобранном правиле этого
    // сказать нельзя.
    let narrows = !matches!(rule.action, RuleAction::Deny | RuleAction::Reject);
    let applied = apply(host, &firewall, &step, narrows)?;
    if let Some(result) = interrupted(&applied) {
        return Ok(result);
    }
    let after = current(host)?;
    // Правило убрано из работающих настроек, а из постоянных не удалось:
    // в списке оно останется с пометкой, и это не отказ.
    if let Applied::RuntimeOnly(detail) = applied {
        return Ok(FirewallRuleResult::RuntimeOnly { detail });
    }
    if after.rules.iter().any(|rule| rule.id == id) {
        return refuse(FirewallFailure::about(FirewallReason::NotApplied, id, ""));
    }
    Ok(FirewallRuleResult::Done {
        id: None,
        shadowed: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firewall::host::testing::{output, refusal, Fake};

    /// Ответ скрипта состояния на сервере с UFW и такими правилами.
    fn ufw_state(active: bool, rules: &[&str]) -> String {
        format!(
            "MARK ufw\nversion 0.36.2\nactive {}\nincoming deny\nMARK ufw-rules\n{}\nMARK ufw-apps\n[OpenSSH]\nports=22/tcp\n",
            if active { "yes" } else { "no" },
            rules.join("\n")
        )
    }

    /// Ответ скрипта состояния на сервере с firewalld. `runtime` — строки
    /// работающих настроек зоны; без них firewalld остановлен.
    fn firewalld_state(runtime: Option<&str>, permanent: &str) -> String {
        let zone = |text: &str| format!("public\n  target: default\n{text}");
        format!(
            "MARK firewalld\nrunning {}\nzone public\nzones public\n{}MARK firewalld-permanent\n{}MARK firewalld-services\nservice ssh\n  <port protocol=\"tcp\" port=\"22\"/>\n",
            if runtime.is_some() { "yes" } else { "no" },
            runtime
                .map(|text| format!("MARK firewalld-runtime\n{}", zone(text)))
                .unwrap_or_default(),
            zone(permanent)
        )
    }

    /// Сервер, который отвечает этими состояниями по порядку чтения.
    /// Соединение принято на порту 2222.
    fn server(provider: &'static str, states: &[String]) -> Fake {
        Fake {
            provider,
            states: states.iter().cloned().collect(),
            ..Fake::ufw()
        }
    }

    /// Правило из формы.
    fn rule(
        effect: RuleEffect,
        port: u32,
        protocol: RuleProtocol,
        source: Option<&str>,
    ) -> NewFirewallRule {
        NewFirewallRule {
            effect,
            port,
            protocol,
            source: source.map(str::to_string),
        }
    }

    /// Запрет TCP-порта для всех.
    fn deny(port: u32) -> NewFirewallRule {
        rule(RuleEffect::Deny, port, RuleProtocol::Tcp, None)
    }

    /// Разрешение TCP-порта для всех.
    fn allow(port: u32) -> NewFirewallRule {
        rule(RuleEffect::Allow, port, RuleProtocol::Tcp, None)
    }

    const DIR: &str = "/run/servmgrbox-firewall-Ab12Cd";

    /// Скрипт изменил правило и взвёл откат, новое соединение прошло.
    fn confirmed(host: &mut Fake) {
        host.scripts
            .push_back(Ok(output(0, &format!("armed {DIR}\n"), "")));
        host.fresh.push_back(Ok(output(0, "confirmed\n", "")));
    }

    /// Добавлено именно это правило.
    fn done(id: &str) -> FirewallRuleResult {
        FirewallRuleResult::Done {
            id: Some(id.to_string()),
            shadowed: false,
        }
    }

    /// Порт и источник проверяются до любого обращения к серверу, а
    /// источник отдаётся таким, каким его запишет файрвол.
    #[test]
    fn a_rule_is_checked_before_anything_is_sent() {
        for port in [0, 65536, 700_000] {
            let failure = Wanted::parse(&allow(port)).unwrap_err();
            assert_eq!(failure.reason, FirewallReason::BadPort, "{port}");
        }
        for source in ["abc", "10.0.0.0/33", "10.0.0.1; reboot", "1.2.3.4' accept"] {
            let wanted = rule(RuleEffect::Allow, 22, RuleProtocol::Tcp, Some(source));
            assert_eq!(
                Wanted::parse(&wanted).unwrap_err().reason,
                FirewallReason::BadSource,
                "{source}"
            );
            let mut host = Fake::ufw();
            assert_eq!(
                refusal(add(&mut host, &wanted, true)).reason,
                FirewallReason::BadSource
            );
            assert!(host.calls.is_empty(), "{:?}", host.calls);
        }
        let check = |source| {
            Wanted::parse(&rule(RuleEffect::Allow, 22, RuleProtocol::Tcp, source))
                .unwrap()
                .check()
                .source
        };
        assert_eq!(check(Some("10.1.2.3/8")).as_deref(), Some("10.0.0.0/8"));
        assert_eq!(
            check(Some(" 203.0.113.5/32 ")).as_deref(),
            Some("203.0.113.5")
        );
        assert_eq!(check(Some("  ")), None);
        assert_eq!(check(None), None);
        // «Все адреса» — это правило без источника.
        assert_eq!(check(Some("0.0.0.0/0")), None);
    }

    /// Разрешение доступ не сужает: одна команда без отката и нового
    /// соединения, а успех — когда правило найдено в прочитанном заново.
    #[test]
    fn an_allow_is_one_plain_command() {
        let mut host = server(
            "ufw",
            &[
                ufw_state(true, &["ufw allow 2222/tcp"]),
                ufw_state(true, &["ufw allow 2222/tcp", "ufw allow 8080/tcp"]),
            ],
        );
        assert_eq!(
            add(&mut host, &allow(8080), false).unwrap(),
            done("allow 8080/tcp")
        );
        assert_eq!(host.calls_of("run"), ["run ufw 'allow' '8080/tcp'"]);
        assert!(host.calls_of("script").is_empty() && host.calls_of("fresh").is_empty());
        assert!(host.committed);
        assert_eq!(host.calls_of("state").len(), 2);

        let source = rule(
            RuleEffect::Allow,
            5432,
            RuleProtocol::Udp,
            Some("10.9.9.9/8"),
        );
        let mut host = server(
            "ufw",
            &[
                ufw_state(true, &[]),
                ufw_state(
                    true,
                    &["ufw allow from 10.0.0.0/8 to any port 5432 proto udp"],
                ),
            ],
        );
        assert_eq!(
            add(&mut host, &source, false).unwrap(),
            done("allow from 10.0.0.0/8 to any port 5432 proto udp")
        );
        assert_eq!(
            host.calls_of("run"),
            ["run ufw 'allow' 'from' '10.0.0.0/8' 'to' 'any' 'port' '5432' 'proto' 'udp'"]
        );
    }

    /// Запрет при включённом UFW ставится первым, под откатом, и остаётся
    /// после подтверждения новым соединением.
    #[test]
    fn a_deny_goes_first_and_is_confirmed_by_a_new_connection() {
        let wanted = rule(
            RuleEffect::Deny,
            8080,
            RuleProtocol::Tcp,
            Some("203.0.113.9"),
        );
        let mut host = server(
            "ufw",
            &[
                ufw_state(true, &["ufw allow 8080/tcp"]),
                ufw_state(
                    true,
                    &[
                        "ufw deny from 203.0.113.9 to any port 8080 proto tcp",
                        "ufw allow 8080/tcp",
                    ],
                ),
            ],
        );
        confirmed(&mut host);
        assert_eq!(
            add(&mut host, &wanted, false).unwrap(),
            done("deny from 203.0.113.9 to any port 8080 proto tcp")
        );
        assert_eq!(
            host.calls_of("script"),
            ["script rule ufw 90 10 prepend deny from 203.0.113.9 to any port 8080 proto tcp"]
        );
        assert_eq!(host.calls_of("fresh"), [format!("fresh confirm {DIR}")]);
        assert!(host.calls_of("run").is_empty());
    }

    /// `ufw prepend` не заменяет правило с тем же портом и источником,
    /// поэтому оно сначала удаляется — под тем же откатом.
    #[test]
    fn a_deny_over_the_same_allow_removes_it_first() {
        let mut host = server(
            "ufw",
            &[
                ufw_state(
                    true,
                    &["ufw allow 2222/tcp", "ufw limit 8080/tcp", "ufw allow 8080"],
                ),
                ufw_state(
                    true,
                    &["ufw deny 8080/tcp", "ufw allow 2222/tcp", "ufw allow 8080"],
                ),
            ],
        );
        confirmed(&mut host);
        assert_eq!(
            add(&mut host, &deny(8080), false).unwrap(),
            done("deny 8080/tcp")
        );
        assert_eq!(
            host.calls_of("script"),
            ["script rule ufw 90 3 delete limit 8080/tcp 3 prepend deny 8080/tcp"]
        );
    }

    /// У выключенного файрвола проверять нечем: запрет идёт без отката.
    #[test]
    fn a_disabled_firewall_is_changed_without_a_rollback() {
        let mut host = server(
            "ufw",
            &[
                ufw_state(false, &["ufw allow 8080/tcp"]),
                ufw_state(false, &["ufw deny 8080/tcp"]),
            ],
        );
        assert_eq!(
            add(&mut host, &deny(8080), false).unwrap(),
            done("deny 8080/tcp")
        );
        assert_eq!(
            host.calls_of("run"),
            ["run ufw 'delete' 'allow' '8080/tcp' && ufw 'prepend' 'deny' '8080/tcp'"]
        );
        assert!(host.calls_of("script").is_empty());
    }

    /// Правило, которое уже есть, названо так, и на сервере ничего не меняется.
    #[test]
    fn a_rule_that_exists_is_not_added_again() {
        let mut host = server(
            "ufw",
            &[ufw_state(
                true,
                &["ufw allow from 10.0.0.0/8 to any port 5432 proto tcp"],
            )],
        );
        let same = rule(
            RuleEffect::Allow,
            5432,
            RuleProtocol::Tcp,
            Some("10.0.0.7/8"),
        );
        assert_eq!(
            add(&mut host, &same, false).unwrap(),
            FirewallRuleResult::AlreadyPresent {
                id: "allow from 10.0.0.0/8 to any port 5432 proto tcp".to_string()
            }
        );
        assert!(host.calls_of("run").is_empty() && host.calls_of("script").is_empty());
        assert!(!host.committed);
        // Другой протокол, источник или действие — другое правило.
        for other in [
            rule(
                RuleEffect::Allow,
                5432,
                RuleProtocol::Udp,
                Some("10.0.0.0/8"),
            ),
            rule(RuleEffect::Allow, 5432, RuleProtocol::Tcp, None),
            rule(
                RuleEffect::Allow,
                5432,
                RuleProtocol::Tcp,
                Some("10.0.0.0/9"),
            ),
        ] {
            let wanted = Wanted::parse(&other).unwrap();
            let firewall = current(&mut host).unwrap();
            assert!(
                !firewall.rules.iter().any(|rule| wanted.is(rule)),
                "{other:?}"
            );
        }
    }

    /// Запрет порта текущего SSH-соединения без отдельного согласия не
    /// выполняется; с согласием он идёт под откатом.
    #[test]
    fn denying_the_ssh_port_needs_a_consent_of_its_own() {
        let states = [
            ufw_state(true, &["ufw allow 2222/tcp"]),
            ufw_state(true, &["ufw deny 2222/tcp"]),
        ];
        let mut host = server("ufw", &states);
        assert_eq!(
            add(&mut host, &deny(2222), false).unwrap(),
            FirewallRuleResult::NeedsConsent { ssh_port: 2222 }
        );
        assert!(host.calls_of("run").is_empty() && host.calls_of("script").is_empty());
        assert!(!host.committed);
        // Тот же порт по UDP к SSH не относится.
        let udp = rule(RuleEffect::Deny, 2222, RuleProtocol::Udp, None);
        let mut other = server(
            "ufw",
            &[
                ufw_state(false, &[]),
                ufw_state(false, &["ufw deny 2222/udp"]),
            ],
        );
        assert_eq!(add(&mut other, &udp, false).unwrap(), done("deny 2222/udp"));

        let mut host = server("ufw", &states);
        confirmed(&mut host);
        assert_eq!(
            add(&mut host, &deny(2222), true).unwrap(),
            done("deny 2222/tcp")
        );
        assert_eq!(
            host.calls_of("script"),
            ["script rule ufw 90 3 delete allow 2222/tcp 3 prepend deny 2222/tcp"]
        );
    }

    /// Новое соединение не прошло: правила возвращены, файрвол не выключен,
    /// и читать список заново незачем.
    #[test]
    fn a_change_is_rolled_back_when_no_new_connection_gets_through() {
        let mut host = server("ufw", &[ufw_state(true, &["ufw allow 2222/tcp"])]);
        host.scripts
            .push_back(Ok(output(0, &format!("armed {DIR}\n"), "")));
        host.scripts.push_back(Ok(output(0, "rolled-back\n", "")));
        let result = add(&mut host, &deny(2222), true).unwrap();
        assert!(
            matches!(&result, FirewallRuleResult::RolledBack { reason } if reason.contains("connection refused")),
            "{result:?}"
        );
        assert_eq!(host.calls_of("fresh").len(), 3);
        assert_eq!(
            host.calls_of("script")[1],
            format!("script rollback {DIR} ufw rule")
        );
        assert_eq!(host.calls_of("state").len(), 1);

        // Ни новое, ни прежнее соединение не работает: исход неизвестен, а
        // прежние правила сервер вернёт сам.
        let mut host = server("ufw", &[ufw_state(true, &["ufw allow 2222/tcp"])]);
        host.scripts
            .push_back(Ok(output(0, &format!("armed {DIR}\n"), "")));
        assert_eq!(
            add(&mut host, &deny(2222), true).unwrap(),
            FirewallRuleResult::Unverified {
                reason: "connection refused".to_string(),
                rollback_seconds: ROLLBACK_SECONDS
            }
        );
        // Связь оборвалась, пока скрипт работал.
        let mut host = server("ufw", &[ufw_state(true, &["ufw allow 2222/tcp"])]);
        host.scripts.push_back(Err("Connection lost".to_string()));
        assert!(matches!(
            add(&mut host, &deny(2222), true).unwrap(),
            FirewallRuleResult::Unverified { .. }
        ));
    }

    /// Отказ файрвола, откат, который нечем взвести, и скрипт, который не
    /// запустился, — разные причины; во всех случаях ничего не изменено.
    #[test]
    fn refusals_of_the_script_have_their_reasons() {
        for (status, reason) in [
            (16, FirewallReason::Rejected),
            (13, FirewallReason::RollbackUnavailable),
            (12, FirewallReason::RollbackUnavailable),
            (1, FirewallReason::NotStarted),
            (127, FirewallReason::NotStarted),
        ] {
            let mut host = server("ufw", &[ufw_state(true, &[])]);
            host.scripts
                .push_back(Ok(output(status, "", "ERROR: Bad port\n")));
            let failure = refusal(add(&mut host, &deny(8080), false));
            assert_eq!(failure.reason, reason, "{status}");
            assert_eq!(failure.detail, "ERROR: Bad port");
            assert!(host.calls_of("fresh").is_empty());
        }
        // Непонятный ответ скрипта успехом не считается.
        let mut host = server("ufw", &[ufw_state(true, &[])]);
        host.scripts
            .push_back(Ok(output(0, "armed /etc/passwd\n", "")));
        assert!(matches!(
            add(&mut host, &deny(8080), false).unwrap(),
            FirewallRuleResult::Unverified { .. }
        ));
        assert!(host.calls_of("fresh").is_empty());

        // Команда без отката: её отказ — это отказ файрвола с его словами.
        let mut host = server("ufw", &[ufw_state(true, &[])]);
        host.runs
            .push_back(Ok(output(1, "", "ERROR: Could not load logging rules\n")));
        let failure = refusal(add(&mut host, &allow(8080), false));
        assert_eq!(failure.reason, FirewallReason::Rejected);
        assert!(failure.detail.contains("logging rules"));
    }

    /// Файрвол ответил без ошибки, а правила в списке нет: это не успех.
    #[test]
    fn a_rule_that_did_not_appear_is_not_a_success() {
        let mut host = server("ufw", &[ufw_state(true, &["ufw allow 2222/tcp"])]);
        assert_eq!(
            refusal(add(&mut host, &allow(8080), false)).reason,
            FirewallReason::NotApplied
        );
        let mut host = server("ufw", &[ufw_state(true, &["ufw deny 8080/tcp"])]);
        assert_eq!(
            refusal(remove(&mut host, "deny 8080/tcp", false)).reason,
            FirewallReason::NotApplied
        );
    }

    /// Разрешение под запретом для всех добавлено, но помечено: оно не действует.
    #[test]
    fn an_allow_under_a_deny_is_reported_as_shadowed() {
        let mut host = server(
            "ufw",
            &[
                ufw_state(true, &["ufw deny 8080"]),
                ufw_state(true, &["ufw deny 8080", "ufw allow 8080/tcp"]),
            ],
        );
        assert_eq!(
            add(&mut host, &allow(8080), false).unwrap(),
            FirewallRuleResult::Done {
                id: Some("allow 8080/tcp".to_string()),
                shadowed: true
            }
        );
    }

    /// firewalld: разрешение пишется в работающие и постоянные настройки без
    /// перезагрузки; у остановленного — в его файлы.
    #[test]
    fn firewalld_gets_the_rule_in_both_configurations() {
        let before = firewalld_state(Some("  services: ssh\n"), "  services: ssh\n");
        let after = firewalld_state(
            Some("  services: ssh\n  ports: 8080/tcp\n"),
            "  services: ssh\n  ports: 8080/tcp\n",
        );
        let mut host = server("firewalld", &[before, after]);
        assert_eq!(
            add(&mut host, &allow(8080), false).unwrap(),
            done("port 8080/tcp")
        );
        assert_eq!(
            host.calls_of("run"),
            ["run firewall-cmd --zone=public '--add-port=8080/tcp' && firewall-cmd --permanent --zone=public '--add-port=8080/tcp'"]
        );
        assert!(host.calls.iter().all(|call| !call.contains("reload")));

        let source = rule(
            RuleEffect::Allow,
            5432,
            RuleProtocol::Tcp,
            Some("2001:db8::5/32"),
        );
        let text = "rule family=\"ipv6\" source address=\"2001:db8::/32\" port port=\"5432\" protocol=\"tcp\" accept";
        let mut host = server(
            "firewalld",
            &[
                firewalld_state(None, "  services: ssh\n"),
                firewalld_state(
                    None,
                    &format!("  services: ssh\n  rich rules: \n\t{text}\n"),
                ),
            ],
        );
        assert_eq!(add(&mut host, &source, false).unwrap(), done(text));
        assert_eq!(
            host.calls_of("run"),
            [format!(
                "run firewall-offline-cmd --zone=public '--add-rich-rule={text}'"
            )]
        );
    }

    /// firewalld: запрет — rich rule, сначала только в работающих настройках
    /// под откатом, а после подтверждения — в постоянных.
    #[test]
    fn a_firewalld_deny_is_made_permanent_after_the_confirmation() {
        let text = "rule port port=\"2222\" protocol=\"tcp\" drop";
        let before = firewalld_state(Some("  ports: 2222/tcp\n"), "  ports: 2222/tcp\n");
        let with_rule = format!("  ports: 2222/tcp\n  rich rules: \n\t{text}\n");
        let after = firewalld_state(Some(&with_rule), &with_rule);
        let mut host = server("firewalld", &[before.clone(), after]);
        confirmed(&mut host);
        assert_eq!(add(&mut host, &deny(2222), true).unwrap(), done(text));
        assert_eq!(
            host.calls_of("script"),
            [format!(
                "script rule firewalld 90 public add rich-rule {text}"
            )]
        );
        assert_eq!(
            host.calls_of("run"),
            [format!(
                "run firewall-cmd --permanent --zone=public '--add-rich-rule={text}'"
            )]
        );

        // Постоянные настройки записать не удалось: правило действует до
        // перезапуска, и это сказано.
        let runtime_only = firewalld_state(Some(&with_rule), "  ports: 2222/tcp\n");
        let mut host = server("firewalld", &[before, runtime_only]);
        confirmed(&mut host);
        host.runs
            .push_back(Ok(output(1, "", "Error: read-only file system\n")));
        assert_eq!(
            add(&mut host, &deny(2222), true).unwrap(),
            FirewallRuleResult::RuntimeOnly {
                detail: "Error: read-only file system".to_string()
            }
        );
    }

    /// Удаляется именно показанное правило; исчезнувшее и неудаляемое — отказ.
    #[test]
    fn only_a_rule_that_is_still_there_is_removed() {
        let state = ufw_state(
            true,
            &["ufw allow 2222/tcp", "ufw allow out 53", "ufw deny 8080"],
        );
        let mut host = server("ufw", std::slice::from_ref(&state));
        let failure = refusal(remove(&mut host, "allow 9090/tcp", true));
        assert_eq!(
            (failure.reason, failure.target.as_str()),
            (FirewallReason::Changed, "allow 9090/tcp")
        );
        assert_eq!(
            refusal(remove(&mut host, "allow out 53", true)).reason,
            FirewallReason::NotRemovable
        );
        assert!(host.calls_of("run").is_empty() && host.calls_of("script").is_empty());

        // Удаление запрета доступ не сужает: без отката.
        let mut host = server(
            "ufw",
            &[
                state,
                ufw_state(true, &["ufw allow 2222/tcp", "ufw allow out 53"]),
            ],
        );
        assert_eq!(
            remove(&mut host, "deny 8080", false).unwrap(),
            FirewallRuleResult::Done {
                id: None,
                shadowed: false
            }
        );
        assert_eq!(host.calls_of("run"), ["run ufw 'delete' 'deny' '8080'"]);
        assert!(host.calls_of("script").is_empty());
    }

    /// Правило, без которого порт SSH закроется, удаляется только с
    /// согласием; одно из двух таких правил — без него. Удаление разрешения
    /// при включённом файрволе идёт под откатом.
    #[test]
    fn removing_the_rule_that_keeps_ssh_open_needs_a_consent() {
        let only = ufw_state(true, &["ufw allow 2222/tcp", "ufw allow 80/tcp"]);
        let mut host = server("ufw", std::slice::from_ref(&only));
        assert_eq!(
            remove(&mut host, "allow 2222/tcp", false).unwrap(),
            FirewallRuleResult::NeedsConsent { ssh_port: 2222 }
        );
        assert!(host.calls_of("script").is_empty() && !host.committed);

        let mut host = server("ufw", &[only, ufw_state(true, &["ufw allow 80/tcp"])]);
        confirmed(&mut host);
        assert!(matches!(
            remove(&mut host, "allow 2222/tcp", true).unwrap(),
            FirewallRuleResult::Done { .. }
        ));
        assert_eq!(
            host.calls_of("script"),
            ["script rule ufw 90 3 delete allow 2222/tcp"]
        );

        // Порт открыт ещё одним правилом: согласия не нужно, откат — нужен.
        let two = ufw_state(true, &["ufw allow 2222/tcp", "ufw allow 2000:3000/tcp"]);
        let mut host = server("ufw", &[two, ufw_state(true, &["ufw allow 2000:3000/tcp"])]);
        confirmed(&mut host);
        assert!(matches!(
            remove(&mut host, "allow 2222/tcp", false).unwrap(),
            FirewallRuleResult::Done { .. }
        ));
        assert_eq!(host.calls_of("script").len(), 1);

        // Правило для другого порта: ни согласия, ни вопроса, но откат есть.
        let other = ufw_state(true, &["ufw allow 2222/tcp", "ufw allow 80/tcp"]);
        let mut host = server("ufw", &[other, ufw_state(true, &["ufw allow 2222/tcp"])]);
        confirmed(&mut host);
        assert!(matches!(
            remove(&mut host, "allow 80/tcp", false).unwrap(),
            FirewallRuleResult::Done { .. }
        ));
        assert_eq!(
            host.calls_of("script"),
            ["script rule ufw 90 3 delete allow 80/tcp"]
        );
    }

    /// О неразобранном правиле неизвестно, что оно открывает: его удаление
    /// требует того же согласия.
    #[test]
    fn removing_a_rule_that_was_not_understood_needs_a_consent() {
        let state = ufw_state(
            true,
            &[
                "ufw allow 2222/tcp",
                "ufw allow from 192.0.2.7 port 1234 to any port 9002 proto udp",
            ],
        );
        let id = "allow from 192.0.2.7 port 1234 to any port 9002 proto udp";
        let mut host = server("ufw", std::slice::from_ref(&state));
        assert_eq!(
            remove(&mut host, id, false).unwrap(),
            FirewallRuleResult::NeedsConsent { ssh_port: 2222 }
        );
        let mut host = server("ufw", &[state, ufw_state(true, &["ufw allow 2222/tcp"])]);
        confirmed(&mut host);
        assert!(matches!(
            remove(&mut host, id, true).unwrap(),
            FirewallRuleResult::Done { .. }
        ));
        assert_eq!(
            host.calls_of("script"),
            ["script rule ufw 90 12 delete allow from 192.0.2.7 port 1234 to any port 9002 proto udp"]
        );
    }

    /// firewalld: правило убирается оттуда, где оно есть. Из работающих
    /// настроек — под откатом, из одних постоянных — без него.
    #[test]
    fn a_firewalld_rule_is_removed_where_it_is() {
        let runtime = "  services: ssh\n  ports: 2222/tcp 9090/tcp\n";
        let permanent = "  services: ssh\n  ports: 2222/tcp 7000/tcp\n";
        let before = firewalld_state(Some(runtime), permanent);

        let after = firewalld_state(
            Some("  ports: 2222/tcp 9090/tcp\n"),
            "  ports: 2222/tcp 7000/tcp\n",
        );
        let mut host = server("firewalld", &[before.clone(), after]);
        confirmed(&mut host);
        assert!(matches!(
            remove(&mut host, "service ssh", false).unwrap(),
            FirewallRuleResult::Done { .. }
        ));
        assert_eq!(
            host.calls_of("script"),
            ["script rule firewalld 90 public remove service ssh"]
        );
        assert_eq!(
            host.calls_of("run"),
            ["run firewall-cmd --permanent --zone=public '--remove-service=ssh'"]
        );

        // Только в работающих настройках: постоянные не трогаются.
        let after = firewalld_state(Some("  services: ssh\n  ports: 2222/tcp\n"), permanent);
        let mut host = server("firewalld", &[before.clone(), after]);
        confirmed(&mut host);
        remove(&mut host, "port 9090/tcp", false).unwrap();
        assert_eq!(
            host.calls_of("script"),
            ["script rule firewalld 90 public remove port 9090/tcp"]
        );
        assert!(host.calls_of("run").is_empty());

        // Только в постоянных: сейчас оно не действует, откат не нужен.
        let after = firewalld_state(Some(runtime), "  services: ssh\n  ports: 2222/tcp\n");
        let mut host = server("firewalld", &[before.clone(), after]);
        remove(&mut host, "port 7000/tcp", false).unwrap();
        assert!(host.calls_of("script").is_empty());
        assert_eq!(
            host.calls_of("run"),
            ["run firewall-cmd --permanent --zone=public '--remove-port=7000/tcp'"]
        );

        // Единственное правило, которое держит порт SSH открытым.
        let mut host = server("firewalld", &[before]);
        assert_eq!(
            remove(&mut host, "port 2222/tcp", false).unwrap(),
            FirewallRuleResult::NeedsConsent { ssh_port: 2222 }
        );
    }

    /// Без файрвола и без прав root действие не начинается, и причина названа.
    #[test]
    fn nothing_is_changed_without_a_firewall_or_root() {
        let mut absent = Fake {
            provider: "",
            ..Fake::ufw()
        };
        assert_eq!(
            refusal(add(&mut absent, &allow(80), false)).reason,
            FirewallReason::NotInstalled
        );
        let mut plain = Fake {
            gap: Some((
                crate::models::FirewallGap::NeedsRoot,
                "not in sudoers".to_string(),
            )),
            ..Fake::ufw()
        };
        let failure = refusal(remove(&mut plain, "allow 22/tcp", true));
        assert_eq!(
            (failure.reason, failure.detail.as_str()),
            (FirewallReason::NeedsRoot, "not in sudoers")
        );
        assert!(plain.calls_of("run").is_empty() && plain.calls_of("script").is_empty());
    }
}
