//! Файрвол сервера: UFW и firewalld.
//!
//! Включение файрвола может отрезать доступ по SSH, поэтому оно идёт в три
//! шага. Сначала строится план: порт текущего SSH-соединения и правило,
//! которое надо добавить. Затем скрипт `scripts/firewall_change.sh` взводит
//! на сервере откат по сроку и включает файрвол. Наконец приложение открывает
//! подряд два новых SSH-соединения со случайных портов и по второму отменяет
//! откат; если они не прошли, файрвол выключается снова. Почему одного мало,
//! сказано у `enable::verify`.
//!
//! Так же проверяется правило, которое сужает доступ: запрет и удаление
//! разрешения (`change.rs`). Если новые соединения не прошли, возвращаются
//! прежние правила, а файрвол остаётся включённым. Успех объявляется, только
//! когда изменение найдено в прочитанном заново состоянии (`state.rs`).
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
    FirewallActionResult, FirewallEnablePlan, FirewallRuleCheck, FirewallRuleResult, FirewallState,
    NewFirewallRule,
};
use crate::ssh::{with_client, with_long_work_client};
use crate::storage::Store;
use crate::AppError;
use enable::{enable, plan};
use host::SshHost;
use std::time::Duration;

/// Сколько ждать молчащий скрипт включения: `systemctl enable --now` и
/// загрузка правил могут занять заметное время.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(60);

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

/// Файрвол сервера для экрана: какой установлен, включён ли, его правила и
/// порт SSH-соединения. Правила читаются от root; без него состояние
/// неизвестно, и ответ говорит почему. На сервере ничего не меняет.
pub fn read(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<FirewallState, AppError> {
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
pub fn check_rule(rule: &NewFirewallRule) -> Result<FirewallRuleCheck, AppError> {
    change::Wanted::parse(rule)
        .map(|wanted| wanted.check())
        .map_err(AppError::from)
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
) -> Result<FirewallRuleResult, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, profile| {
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
) -> Result<FirewallRuleResult, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, profile| {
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
) -> Result<FirewallActionResult, AppError> {
    let expected = match expected_ssh_port {
        Some(port) => Some(
            u16::try_from(port)
                .ok()
                .filter(|port| *port != 0)
                .ok_or_else(|| AppError::from(FirewallFailure::new(FirewallReason::BadPort)))?,
        ),
        None => None,
    };
    with_long_work_client(store, server_id, operation_id, |client, profile| {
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
) -> Result<FirewallActionResult, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, profile| {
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
) -> Result<FirewallEnablePlan, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        plan(&mut SshHost {
            client,
            profile,
            store,
        })
        .map(|(_, plan)| plan)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;
    use crate::firewall::host::testing::{LiveHost, LIVE_ADDRESS};
    use crate::models::{
        Firewall, FirewallGap, RuleAction, RuleEffect, RuleProtocol, RuleScope, ServerProfile,
        SshAccess, SshPort, SshPortSource, UnlistedPorts,
    };
    use crate::ssh::SshClient;
    use crate::sudo::run_root_script;
    use enable::{valid_rollback_dir, ENABLE_SCRIPT};

    /// На сервере: включение UFW оставляет SSH доступным и подтверждается
    /// новым соединением; если новое соединение файрвол не пропускает,
    /// включение откатывается.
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
        assert!(!state::current(&mut host).unwrap().enabled);

        let enabled = enable(&mut host, Some(22)).unwrap();
        assert_eq!(enabled, FirewallActionResult::Done);
        assert!(state::current(&mut host).unwrap().enabled);
        assert!(host.sh("ufw show added").contains("ufw allow 22/tcp"));
        assert_eq!(host.sh(leftovers), "0");
        SshClient::connect_for_tests(LIVE_ADDRESS, "root", "servmgrbox123")
            .expect("a new connection works while the firewall is on");

        assert_eq!(
            enable::disable(&mut host).unwrap(),
            FirewallActionResult::Done
        );
        assert!(!state::current(&mut host).unwrap().enabled);

        // SSH разрешён только чужому адресу: правило для порта есть, поэтому
        // общее не добавляется, а новое соединение файрвол не пропустит.
        host.sh("ufw --force reset >/dev/null 2>&1; ufw allow from 203.0.113.5 to any port 22 proto tcp");
        let (_, second) = plan(&mut host).unwrap();
        assert!(second.rule_exists);
        let blocked = enable(&mut host, Some(22)).unwrap();
        assert!(
            matches!(blocked, FirewallActionResult::RolledBack { .. }),
            "{blocked:?}"
        );
        assert!(!state::current(&mut host).unwrap().enabled);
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
        crate::storage::tests::save(store, &crate::storage::tests::server(draft)).id
    }

    /// Идентификаторы правил по порядку.
    fn ids(firewall: &Firewall) -> Vec<&str> {
        firewall.rules.iter().map(|rule| rule.id.as_str()).collect()
    }

    /// Хранилище заперли при открытых соединениях: проверить изменение новым
    /// входом нечем, поэтому мастер-пароль просят до него, и на сервере ничего
    /// не меняется.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_locked_vault_asks_before_a_narrowing_change() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let (live, root) = crate::ssh::live_tests::fw_server();
        let rule = |effect, port| NewFirewallRule {
            effect,
            port,
            protocol: RuleProtocol::Tcp,
            source: None,
        };
        let sh = |command: &str| {
            with_client(&live.store, &root, None, |client, _| {
                client.exec_ok(command)
            })
            .unwrap()
        };
        sh("ufw --force reset >/dev/null 2>&1; ufw allow 22/tcp >/dev/null && ufw --force enable >/dev/null");
        // Соединение для долгой работы открывается этим действием.
        add_rule(
            &live.store,
            &root,
            &rule(RuleEffect::Allow, 8081),
            false,
            None,
        )
        .unwrap();
        live.store.credentials().lock();
        let locked = add_rule(
            &live.store,
            &root,
            &rule(RuleEffect::Deny, 8082),
            false,
            None,
        );
        let rules = sh("ufw show added");
        // Правило, которое доступа не сужает, пароля не требует.
        let widened = add_rule(
            &live.store,
            &root,
            &rule(RuleEffect::Allow, 8083),
            false,
            None,
        );
        sh("ufw --force reset >/dev/null 2>&1");
        assert!(
            locked
                .as_ref()
                .is_err_and(|error| matches!(error, AppError::MasterPasswordRequired { .. })),
            "{locked:?}"
        );
        assert!(!rules.contains("8082"), "{rules}");
        assert!(
            matches!(widened, Ok(FirewallRuleResult::Done { .. })),
            "{widened:?}"
        );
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

    /// Порт SSH открыт правилом `ufw limit`: оно отклоняет шестое соединение за
    /// полминуты, а каждая проверка тратит два. Изменения подряд всё равно
    /// остаются на сервере. Приложение подключено через промежуточный сервер, и
    /// ограничен только его адрес: соседние тесты ходят на этот же сервер.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_limited_ssh_port_does_not_undo_changes() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let (direct, root) = crate::ssh::live_tests::fw_server();
        let sh = |command: &str| {
            with_client(&direct.store, &root, None, |client, _| {
                client.exec_ok(command)
            })
            .unwrap()
            .trim()
            .to_string()
        };
        let (live, server) = crate::ssh::live_tests::fw_server_through_a_gate(&sh("hostname -i"));
        let store = &live.store;
        let seen = with_client(store, &server, None, |client, _| {
            client.exec_ok("echo $SSH_CONNECTION")
        })
        .unwrap();
        let gate = seen.split(' ').next().unwrap();
        sh(&format!("ufw --force reset >/dev/null 2>&1; ufw limit from {gate} to any port 22 proto tcp >/dev/null; ufw allow 22/tcp >/dev/null; ufw --force enable >/dev/null"));
        for port in [8080, 8081, 8082, 8083] {
            let deny = new_rule(RuleEffect::Deny, port, None);
            let started = std::time::Instant::now();
            let result = add_rule(store, &server, &deny, false, None).unwrap();
            println!("the change of {port} took {:?}", started.elapsed());
            assert!(is_done(&result), "{port}: {result:?}");
            assert!(sh("ufw show added").contains(&format!("ufw deny {port}/tcp")));
        }
        sh("ufw --force reset >/dev/null 2>&1");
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
            FirewallFailure::of(&error)
                .unwrap_or_else(|| panic!("{error}"))
                .reason,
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

    /// Ответ на подтверждение потерян, а операция отменена посреди работы:
    /// что сказано об исходе, то и на сервере. «Отменено» — правила нет,
    /// «сделано» — правило есть.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_what_is_said_about_a_change_is_what_the_server_has() {
        let _turn = crate::remote_write::live_tests::firewall_server_turn();
        let mut host = LiveHost::connect();
        host.sh("ufw --force reset >/dev/null 2>&1; rm -rf /run/servmgrbox-firewall-* /tmp/servmgrbox-firewall-*; ufw allow 22/tcp; ufw --force enable");
        let present = |host: &mut LiveHost, rule: &str| {
            host.sh("ufw show added")
                .lines()
                .any(|line| line == format!("ufw {rule}"))
        };

        host.lost = 1;
        let result = change::add(&mut host, &new_rule(RuleEffect::Deny, 7001, None), false);
        assert!(is_done(&result.clone().unwrap()), "{result:?}");
        assert!(present(&mut host, "deny 7001/tcp"));
        host.lost = 1;
        let result = change::remove(&mut host, "allow 22/tcp", false).unwrap();
        assert_eq!(result, FirewallRuleResult::NeedsConsent { ssh_port: 22 });

        let (live, root) = crate::ssh::live_tests::fw_server();
        let store = &live.store;
        // Первое соединение долгое; дальше изменение идёт меньше секунды.
        add_rule(
            store,
            &root,
            &new_rule(RuleEffect::Deny, 7100, None),
            false,
            None,
        )
        .unwrap();
        let (mut cancelled, mut finished) = (0, 0);
        for step in 1..=12_u32 {
            let port = 7100 + step;
            let operation = format!("firewall-cancel-{step}");
            let result = std::thread::scope(|scope| {
                scope.spawn(|| {
                    std::thread::sleep(Duration::from_millis(u64::from(step) * 80));
                    let _ = crate::ssh::cancel_operation(&operation);
                });
                add_rule(
                    store,
                    &root,
                    &new_rule(RuleEffect::Deny, port, None),
                    false,
                    Some(&operation),
                )
            });
            let there = present(&mut host, &format!("deny {port}/tcp"));
            match result {
                Ok(result) => {
                    assert!(is_done(&result) && there, "{port}: {result:?}, {there}");
                    finished += 1;
                }
                Err(error) => {
                    assert!(!there, "{port}: {error}, but the rule is there");
                    cancelled += 1;
                }
            }
        }
        assert!(cancelled > 0 && finished > 0, "{cancelled} {finished}");
        host.sh("ufw --force reset >/dev/null 2>&1");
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

        // Порт SSH открыт и до перезапуска: новое соединение прошло бы и без
        // службы ssh, но в постоянных настройках она последняя.
        sh("firewall-cmd --add-port=22/tcp");
        assert_eq!(
            remove_rule(store, &root, "service ssh", false, None).unwrap(),
            FirewallRuleResult::NeedsConsent { ssh_port: 22 }
        );
        assert!(is_done(
            &remove_rule(store, &root, "port 22/tcp", false, None).unwrap()
        ));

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
        let profile = crate::storage::tests::save(&store, &crate::storage::tests::server(draft));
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
                .is_some_and(|error| error.to_string().contains("sudo password was rejected")),
            "a wrong sudo password is reported"
        );
        let _ = std::fs::remove_dir_all(&dir);

        root.sh("ufw --force reset >/dev/null 2>&1");
    }
}
