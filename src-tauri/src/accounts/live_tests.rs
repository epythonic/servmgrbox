//! Раздел на настоящих серверах: Alpine с BusyBox (`sbx-alpine-fw`) и Debian с
//! shadow-utils (`sbx-debian-firewalld`). Серверы и запуск описаны в
//! `remote_write::live_tests`. Вход каждый раз проверяется настоящим
//! соединением.

use super::testing::{list as names, reason_of};
use super::*;
use crate::accounts::{AccountProtection, LoginState, NewAccountPart, ShellState};
use crate::models::ServerProfile;
use crate::remote_write::live_tests::{firewall_server_turn, sh};
use crate::server_call::ServerCall;
use crate::ssh::live_tests::{firewalld_server, fw_server, Live};
use crate::ssh::{cancel_operation, SshClient};
use crate::sudo::live_tests::{root_client, LiveAccount, ADDRESS, PASSWORD};
use crate::sudo::RightsGap;
use crate::AppError;
use std::time::Duration;

/// Тестовый сервер: хранилище, профиль root и порт.
struct Stand {
    live: Live,
    root: String,
    port: u16,
}

impl Stand {
    /// Готовит на сервере группу `ops`, которая даёт sudo без пароля, и
    /// пользователя `boss` в ней; всё от прошлых прогонов удаляется.
    fn new(live: Live, root: String, port: u16) -> Self {
        let stand = Self { live, root, port };
        stand.clean();
        stand.sh("groupadd ops 2>/dev/null || addgroup ops; groupadd doors 2>/dev/null || addgroup doors; mkdir -p /etc/sudoers.d; echo '%ops ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/ops; chmod 440 /etc/sudoers.d/ops");
        let made = stand.create("boss", Some(PASSWORD), &["ops", "doors"]);
        assert_eq!(made, Ok(AccountOutcome::Done));
        stand
    }

    /// Команда от root.
    fn sh(&self, command: &str) -> String {
        with_client(
            &ServerCall::new(&self.live.store, &self.root),
            |client, _| client.exec_ok(command),
        )
        .unwrap()
        .trim()
        .to_string()
    }

    /// Убирает то, что создают тесты, и возвращает настройки sshd.
    fn clean(&self) {
        self.sh("for u in boss ann kim part; do pkill -KILL -u $u; userdel -r $u || deluser --remove-home $u; done >/dev/null 2>&1; for g in ops doors crew; do groupdel $g || delgroup $g; done >/dev/null 2>&1; rm -f /etc/sudoers.d/ops; if grep -q '^AllowGroups' /etc/ssh/sshd_config; then sed -i '/^AllowGroups/d' /etc/ssh/sshd_config; pkill -HUP -o sshd; sleep 1; fi; true");
    }

    /// Профиль другого пользователя этого сервера.
    fn user(&self, name: &str) -> ServerProfile {
        self.live.trusted_server_as(self.port, name)
    }

    /// Создаёт пользователя от root.
    fn create(
        &self,
        name: &str,
        password: Option<&str>,
        groups: &[&str],
    ) -> Result<AccountOutcome, AppError> {
        let input = NewAccount {
            name: name.to_string(),
            home: String::new(),
            shell: "/bin/sh".to_string(),
            groups: names(groups),
            password: password.map(str::to_string),
        };
        create(&ServerCall::new(&self.live.store, &self.root), &input)
    }

    /// Входит ли пользователь с этим паролем.
    fn enters(&self, name: &str, password: &str) -> bool {
        SshClient::connect_for_tests(&format!("127.0.0.1:{}", self.port), name, password).is_ok()
    }

    /// Дополнительные группы пользователя.
    fn groups(&self, name: &str) -> Vec<String> {
        let list = list(&ServerCall::new(&self.live.store, &self.root)).unwrap();
        let user = list.users.into_iter().find(|user| user.name == name);
        let mut groups = user.unwrap().supplementary_groups;
        groups.sort();
        groups
    }

    /// UID пользователя.
    fn uid(&self, name: &str) -> u32 {
        self.sh(&format!("id -u {name}")).parse().unwrap()
    }

    /// Состояние входа пользователя, как его видит экран.
    fn state(&self, name: &str) -> LoginState {
        match logins(&ServerCall::new(&self.live.store, &self.root)).unwrap() {
            AccountLogins::Read { logins } => {
                logins
                    .iter()
                    .find(|login| login.name == name)
                    .unwrap()
                    .state
            }
            unknown @ AccountLogins::Unknown { .. } => panic!("{unknown:?}"),
        }
    }
}

impl Drop for Stand {
    /// Убирает за собой, если тест не упал: упавший оставляет сервер как есть
    /// для разбора, а следующий прогон начнёт с уборки.
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.clean();
        }
    }
}

/// Выполняет проверку на обоих серверах по очереди.
fn on_both(check: impl Fn(&Stand)) {
    {
        let _turn = firewall_server_turn();
        let (live, root) = fw_server();
        check(&Stand::new(live, root, 2224));
    }
    if let Some((live, root, _turn)) = firewalld_server() {
        check(&Stand::new(live, root, 2227));
    }
}

/// Создание, блокировка, пароль и разблокировка: слово экрана каждый раз
/// совпадает с тем, пускает ли сервер.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_state_agrees_with_a_real_login() {
    on_both(|stand| {
        let store = &stand.live.store;
        let root = &stand.root;
        assert_eq!(
            stand.create("ann", Some("First-1x"), &["doors"]),
            Ok(AccountOutcome::Done)
        );
        let uid = stand.uid("ann");
        assert_eq!(stand.state("ann"), LoginState::Open);
        assert!(stand.enters("ann", "First-1x"));
        assert_eq!(stand.groups("ann"), ["doors"]);

        let stale = set_lock(&ServerCall::new(store, root), "ann", uid + 1, true);
        assert_eq!(reason_of(stale), AccountReason::Changed);
        assert!(stand.enters("ann", "First-1x"));

        let locked = set_lock(&ServerCall::new(store, root), "ann", uid, true);
        assert_eq!(locked, Ok(AccountOutcome::Done));
        assert_eq!(stand.state("ann"), LoginState::Locked);
        assert!(!stand.enters("ann", "First-1x"));

        let changed = set_password(
            &ServerCall::new(store, root),
            "ann",
            uid,
            "Second 1:x'",
            false,
        );
        assert_eq!(changed, Ok(AccountOutcome::StillClosed));
        assert!(!stand.enters("ann", "Second 1:x'"));
        let opened = set_lock(&ServerCall::new(store, root), "ann", uid, false);
        assert_eq!(opened, Ok(AccountOutcome::Done));
        assert!(stand.enters("ann", "Second 1:x'"));

        assert_eq!(stand.create("kim", None, &[]), Ok(AccountOutcome::Done));
        assert_eq!(stand.state("kim"), LoginState::KeyOnly);
        let kim = stand.uid("kim");
        set_lock(&ServerCall::new(store, root), "kim", kim, true).unwrap();
        assert_eq!(stand.state("kim"), LoginState::Locked);
        let opened = set_lock(&ServerCall::new(store, root), "kim", kim, false);
        assert_eq!(opened, Ok(AccountOutcome::KeyOnly));

        assert_eq!(
            reason_of(stand.create("ann", None, &[])),
            AccountReason::NameTaken
        );
        // Прошлые входы завершаются не сразу, а с процессами запись не удалить.
        stand.sh("pkill -KILL -u ann; sleep 1; true");
        let plan = removal_plan(&ServerCall::new(store, root), "ann").unwrap();
        assert_eq!((plan.uid, plan.home_kept, plan.crontab), (uid, None, false));
        let removed = remove(&ServerCall::new(store, root), "ann", uid, &plan.home, true);
        assert_eq!(removed, Ok(AccountOutcome::Done));
        assert_eq!(stand.sh("ls /home | grep -c '^ann$' || true"), "0");
        assert_eq!(
            reason_of(remove(
                &ServerCall::new(store, root),
                "root",
                0,
                "/root",
                false
            )),
            AccountReason::IsRoot
        );
    });
}

/// Пароль, который поставить нечем, не выдаётся за полный успех и не
/// называется отказом: пользователь уже есть.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_user_without_the_password_is_called_partly_created() {
    on_both(|stand| {
        let tool = stand.sh("PATH=$PATH:/usr/sbin:/sbin; command -v chpasswd");
        stand.sh(&format!("mv {tool} {tool}.off"));
        let made = stand.create("part", Some("First-1x"), &[]);
        stand.sh(&format!("mv {tool}.off {tool}"));
        assert_eq!(
            made,
            Ok(AccountOutcome::CreatedPartly {
                missing: vec![NewAccountPart::Password],
                detail: "chpasswd".to_string()
            })
        );
        assert!(stand.uid("part") >= 1000);
    });
}

/// Своя запись: группа, которая даёт sudo, возвращается без согласия и уходит
/// с ним; группа, без которой не пускает sshd, возвращается всегда.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_own_account_is_checked_by_a_new_connection() {
    on_both(|stand| {
        let store = &stand.live.store;
        let boss = stand.user("boss").id;
        let uid = stand.uid("boss");
        let both = names(&["doors", "ops"]);

        // Имя `ops` приложению не известно: потерю root показывает проверка.
        let asked = set_groups(
            &ServerCall::new(store, &boss),
            "boss",
            &both,
            &names(&["doors"]),
            false,
        );
        assert_eq!(
            asked,
            Ok(AccountOutcome::AdminAccessAtRisk {
                groups: names(&["ops"])
            })
        );
        assert_eq!(stand.groups("boss"), both);

        stand.sh(
            "echo 'AllowGroups root doors' >> /etc/ssh/sshd_config; pkill -HUP -o sshd; sleep 1",
        );
        for consent in [false, true] {
            let shut = set_groups(
                &ServerCall::new(store, &boss),
                "boss",
                &both,
                &names(&["ops"]),
                consent,
            );
            assert!(
                matches!(shut, Ok(AccountOutcome::RolledBack { .. })),
                "{shut:?}"
            );
            assert_eq!(stand.groups("boss"), both);
        }
        assert!(stand.enters("boss", PASSWORD));

        for shell in ["/bin/false", "/usr/sbin/nologin"] {
            assert_eq!(
                reason_of(set_shell(
                    &ServerCall::new(store, &boss),
                    "boss",
                    uid,
                    "/bin/sh",
                    shell
                )),
                AccountReason::OwnShell
            );
        }
        let list = list(&ServerCall::new(store, &boss)).unwrap();
        // Программа есть, но команд не выполняет: видно только по соединению.
        let useless = set_shell(
            &ServerCall::new(store, &boss),
            "boss",
            uid,
            "/bin/sh",
            "/bin/cat",
        );
        if list.can_change_shell {
            assert!(
                matches!(useless, Ok(AccountOutcome::RolledBack { .. })),
                "{useless:?}"
            );
            assert_eq!(stand.sh("grep ^boss: /etc/passwd | cut -d: -f7"), "/bin/sh");
        } else {
            assert_eq!(reason_of(useless), AccountReason::ToolMissing);
        }

        assert_eq!(
            set_password(
                &ServerCall::new(store, &boss),
                "boss",
                uid,
                "Other-1x",
                false
            ),
            Ok(AccountOutcome::OwnPassword)
        );
        assert!(stand.enters("boss", PASSWORD));
        assert_eq!(
            reason_of(set_lock(&ServerCall::new(store, &boss), "boss", uid, true)),
            AccountReason::IsActive
        );

        let left = set_groups(
            &ServerCall::new(store, &boss),
            "boss",
            &both,
            &names(&["doors"]),
            true,
        );
        assert_eq!(left, Ok(AccountOutcome::Done));
        assert_eq!(stand.groups("boss"), ["doors"]);
        let user = list.users.iter().find(|user| user.name == "boss").unwrap();
        assert_eq!(user.protection, Some(AccountProtection::Active));
        assert_eq!(user.shell_state, ShellState::Login);

        // Хранилище заперли: новым соединением не проверить, и изменение не
        // начинается, а просит мастер-пароль.
        store.credentials().lock();
        let locked = set_groups(
            &ServerCall::new(store, &boss),
            "boss",
            &names(&["doors"]),
            &both,
            true,
        );
        assert!(
            locked
                .as_ref()
                .is_err_and(|error| matches!(error, AppError::MasterPasswordRequired { .. })),
            "{locked:?}"
        );
        assert_eq!(stand.groups("boss"), ["doors"]);
    });
}

/// Без root список есть, а состояние входа неизвестно; изменение отклоняется
/// до начала.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_user_without_root_sees_the_list_only() {
    on_both(|stand| {
        let store = &stand.live.store;
        let created = stand.create("ann", Some(PASSWORD), &[]);
        assert_eq!(created, Ok(AccountOutcome::Done));
        let ann = stand.user("ann").id;
        let found = list(&ServerCall::new(store, &ann)).unwrap();
        assert!(found.users.iter().any(|user| user.name == "boss"));
        assert_eq!(found.active, "ann");
        let unknown = logins(&ServerCall::new(store, &ann)).unwrap();
        assert!(
            matches!(
                unknown,
                AccountLogins::Unknown {
                    reason: RightsGap::NeedsRoot,
                    ..
                }
            ),
            "{unknown:?}"
        );
        assert_eq!(
            reason_of(create_group(&ServerCall::new(store, &ann), "crew")),
            AccountReason::NeedsRoot
        );
    });
}

/// Группы: обычный номер, занятое имя, основная группа, прежний GID.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_groups_are_created_and_deleted() {
    on_both(|stand| {
        let store = &stand.live.store;
        let root = &stand.root;
        assert_eq!(
            create_group(&ServerCall::new(store, root), "crew"),
            Ok(AccountOutcome::Done)
        );
        let of = |name: &str| {
            let list = list(&ServerCall::new(store, root)).unwrap();
            list.groups.into_iter().find(|group| group.name == name)
        };
        let crew = of("crew").unwrap();
        assert!(!crew.system && crew.local, "{crew:?}");
        assert_eq!(
            reason_of(create_group(&ServerCall::new(store, root), "crew")),
            AccountReason::NameTaken
        );
        let boss = of("boss").unwrap();
        assert_eq!(boss.primary_of, ["boss"]);
        assert_eq!(
            reason_of(delete_group(
                &ServerCall::new(store, root),
                "boss",
                boss.gid
            )),
            AccountReason::PrimaryGroup
        );
        assert_eq!(
            reason_of(delete_group(
                &ServerCall::new(store, root),
                "crew",
                crew.gid + 1
            )),
            AccountReason::Changed
        );
        assert_eq!(
            delete_group(&ServerCall::new(store, root), "crew", crew.gid),
            Ok(AccountOutcome::Done)
        );
        assert_eq!(of("crew"), None);
    });
}

/// Свой пароль, которым открывается и sudo: сохранённый после смены уже не
/// подходит, но исход известен.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_own_password_is_changed_with_a_known_outcome() {
    on_both(|stand| {
        let store = &stand.live.store;
        let made = stand.create("ann", Some(PASSWORD), &[]);
        assert_eq!(made, Ok(AccountOutcome::Done));
        stand.sh("echo 'ann ALL=(ALL) ALL' >> /etc/sudoers.d/ops");
        let (ann, uid) = (stand.user("ann").id, stand.uid("ann"));
        let changed = set_password(&ServerCall::new(store, &ann), "ann", uid, "Other-1x", true);
        assert_eq!(changed, Ok(AccountOutcome::Done));
        assert!(stand.enters("ann", "Other-1x") && !stand.enters("ann", PASSWORD));
    });
}

/// Оболочка входа tcsh не понимает `$(…)`, а изменения всё равно проходят.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_changes_work_for_a_user_whose_login_shell_is_tcsh() {
    let _turn = firewall_server_turn();
    let (live, root) = fw_server();
    let stand = Stand::new(live, root, 2224);
    let store = &stand.live.store;
    stand.sh("echo 'cshuser ALL=(ALL) NOPASSWD: ALL' >> /etc/sudoers.d/ops");
    stand.create("ann", Some(PASSWORD), &[]).unwrap();
    let (user, uid) = (stand.user("cshuser").id, stand.uid("ann"));
    let locked = set_lock(&ServerCall::new(store, &user), "ann", uid, true);
    assert_eq!(locked, Ok(AccountOutcome::Done));
    assert_eq!(stand.state("ann"), LoginState::Locked);
}

/// Пустое поле оболочки значит `/bin/sh`, и вернуть его тоже надо уметь.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_an_empty_own_shell_is_put_back() {
    let Some((live, root, _turn)) = firewalld_server() else {
        return;
    };
    let stand = Stand::new(live, root, 2227);
    stand.sh("sed -i 's#^\\(boss:.*:\\)[^:]*$#\\1#' /etc/passwd");
    let (boss, uid) = (stand.user("boss").id, stand.uid("boss"));
    let useless = set_shell(
        &ServerCall::new(&stand.live.store, &boss),
        "boss",
        uid,
        "",
        "/bin/cat",
    );
    assert!(
        matches!(useless, Ok(AccountOutcome::RolledBack { .. })),
        "{useless:?}"
    );
    assert_eq!(stand.sh("grep ^boss: /etc/passwd | cut -d: -f7"), "");
}

/// Группу, в которой состоит пользователь соединения, удалить нельзя: без неё
/// сервер может его не пустить. Выйти из неё можно, это проверяет соединение,
/// и тогда удаление проходит, хотя сеанс группу ещё помнит.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_own_group_is_left_before_it_is_deleted() {
    on_both(|stand| {
        let store = &stand.live.store;
        let boss = stand.user("boss").id;
        let gid = stand
            .sh("getent group doors | cut -d: -f3")
            .parse()
            .unwrap();
        assert_eq!(
            reason_of(delete_group(&ServerCall::new(store, &boss), "doors", gid)),
            AccountReason::OwnGroup
        );
        assert_eq!(stand.groups("boss"), ["doors", "ops"]);
        let both = names(&["doors", "ops"]);
        let left = set_groups(
            &ServerCall::new(store, &boss),
            "boss",
            &both,
            &names(&["ops"]),
            false,
        );
        assert_eq!(left, Ok(AccountOutcome::Done));
        assert_eq!(
            delete_group(&ServerCall::new(store, &boss), "doors", gid),
            Ok(AccountOutcome::Done)
        );
    });
}

/// Отмена в любой миг: либо «отменено» и на сервере прежнее, либо исход, и на
/// сервере новое.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_cancelled_change_says_what_the_server_has() {
    on_both(|stand| {
        let store = &stand.live.store;
        let root = &stand.root;
        // Соединение открыто заранее: иначе отмена пришлась бы на вход.
        create_group(&ServerCall::new(store, root), "crew").unwrap();
        let mut finished = 0;
        for step in 0..8 {
            let before = stand.groups("boss");
            let wanted = if before.contains(&"crew".to_string()) {
                names(&["doors", "ops"])
            } else {
                names(&["crew", "doors", "ops"])
            };
            let operation = format!("accounts-cancel-{}-{step}", stand.port);
            let result = std::thread::scope(|scope| {
                let running = scope.spawn(|| {
                    set_groups(
                        &ServerCall::new(store, root).within(&operation),
                        "boss",
                        &before,
                        &wanted,
                        false,
                    )
                });
                std::thread::sleep(Duration::from_millis(40 * step));
                cancel_operation(&operation);
                running.join().unwrap()
            });
            match result {
                Ok(outcome) => {
                    assert_eq!(outcome, AccountOutcome::Done);
                    assert_eq!(stand.groups("boss"), wanted);
                    finished += 1;
                }
                Err(error) => {
                    assert!(error.is_cancelled());
                    assert_eq!(stand.groups("boss"), before);
                }
            }
        }
        assert!(finished > 0, "every change was cancelled before it began");
    });
}

/// Сеанс помнит GID удалённой группы, и `id -Gn` завершается с ошибкой;
/// пользователь соединения всё равно определяется.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_active_user_is_known_after_their_group_is_deleted() {
    let _turn = firewall_server_turn();
    let mut root = root_client();
    sh(
        &mut root,
        "delgroup acct-gone 2>/dev/null; addgroup acct-gone; addgroup fwadmin acct-gone",
    );
    let mut live = LiveAccount::connect("fwadmin", PASSWORD);
    live.client = SshClient::connect_for_tests(ADDRESS, "fwadmin", PASSWORD).unwrap();
    let mut active = || {
        Server {
            client: &mut live.client,
            profile: &live.profile,
            store: &live.store,
        }
        .active()
        .unwrap()
    };
    assert!(active().groups.contains(&"acct-gone".to_string()));
    sh(&mut root, "delgroup acct-gone");
    assert_eq!(active().name, "fwadmin");
    assert_ne!(live.client.exec("id -Gn").unwrap().exit_code, 0);
}

/// Скрипт, убитый сигналом, не выглядит успешным: его исход неизвестен.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_killed_script_has_an_unknown_outcome() {
    let _turn = firewall_server_turn();
    let mut live = LiveAccount::connect("fwadmin", PASSWORD);
    for script in ["kill -KILL $$", "kill -TERM $$"] {
        let error = live
            .client
            .exec(script)
            .err()
            .map(|error| error.to_string())
            .map(|error| error.to_string())
            .unwrap_or_default();
        assert!(error.contains("signal"), "{script}: {error:?}");
    }
}
