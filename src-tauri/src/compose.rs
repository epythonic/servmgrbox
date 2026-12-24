//! Раздел «Compose»: проекты, их файлы и действия с ними.
//!
//! Проект узнаётся по меткам контейнеров, а ещё не запущенный — по файлам на
//! диске. Нужен ли root, выясняется до действия, и действие запускается не
//! больше одного раза (`docs/AUDIT.md`, пункт 1.9).

pub mod actions;
pub mod files;
pub mod profile;
pub mod projects;
mod session;

/// Сквозные тесты Compose: на `sbx-alpine-fw` с подставным Docker и на
/// `sbx-docker` с настоящим; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::{actions, files, profile, projects};
    use crate::compose_failure::{ComposeFailure, ComposeReason};
    use crate::container_runtime::live_tests::FakeDocker;
    use crate::models::*;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::ssh::live_tests::docker_server;
    use crate::ssh::{quote_shell, with_client};
    use crate::sudo::live_tests::{LiveAccount, PASSWORD};

    const FILE: &str = "/tmp/fake-docker/compose.yml";

    /// Действие выполняется один раз и с нужными правами: их требует закрытая
    /// служба или закрытый файл проекта. Отказ, который напечатала программа,
    /// второго запуска не вызывает.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_compose_action_runs_only_once() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        let act = |live: &mut LiveAccount, action| {
            let request = ComposeActionRequest {
                target: ComposeTarget::File {
                    path: FILE.to_string(),
                },
                action,
                service: None,
                replicas: None,
                agreed: Vec::new(),
                foretold: true,
            };
            actions::perform(&mut live.client, &live.profile, &live.store, &request)
                .map_err(refusal)
                .unwrap_err()
        };
        for (mode, file_mode, user, runs_as) in [
            ("open", "644", "fwpass", "fwpass"),
            ("closed", "644", "fwadmin", "root"),
            ("closed", "644", "fwpass", "root"),
            ("open", "600", "fwpass", "root"),
        ] {
            docker.mode(mode);
            sh(
                &mut docker.root,
                &format!("echo services: > {FILE}; chmod {file_mode} {FILE}"),
            );
            let mut live = LiveAccount::connect(user, PASSWORD);
            for (action, call) in [(ComposeAction::Up, "up -d"), (ComposeAction::Pull, "pull")] {
                let failure = act(&mut live, action);
                assert_eq!(failure.reason, ComposeReason::Failed, "{failure:?}");
                assert_eq!(
                    failure.detail, "sh: /data: Permission denied",
                    "{mode} {user}"
                );
                assert_eq!(docker.calls(call), [format!("{runs_as} compose {call}")]);
            }
        }

        // Файла нет: sudo не нужен, и об этом говорится прямо.
        sh(&mut docker.root, &format!("rm {FILE}"));
        let mut live = LiveAccount::connect("fwpass", "not-the-password");
        let failure = act(&mut live, ComposeAction::Up);
        assert_eq!(
            (failure.reason, failure.target.as_str()),
            (ComposeReason::NoFile, FILE)
        );
        assert!(docker.calls(" up ").is_empty());

        // Служба не отвечает: действие не запускается.
        docker.mode("stopped");
        sh(
            &mut docker.root,
            &format!("echo services: > {FILE}; chmod 644 {FILE}"),
        );
        let mut live = LiveAccount::connect("fwadmin", PASSWORD);
        let failure = act(&mut live, ComposeAction::Up);
        assert_eq!(failure.reason, ComposeReason::Unavailable, "{failure:?}");
        assert!(docker.calls(" up ").is_empty());
    }

    /// Журнал проекта читается с правами среды: у пользователя соединения самой
    /// программы Compose может не быть.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_compose_log_is_read_with_the_rights_of_the_runtime() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        docker.mode("hidden");
        let live = crate::ssh::live_tests::Live::new();
        let id = live.trusted_server_as(2224, "fwpass").id;
        let request = serde_json::from_value(
            serde_json::json!({ "source": "compose", "composeProject": "shop", "lines": 5 }),
        )
        .unwrap();
        // Подставная программа журнала не печатает: важно, кто её вызвал.
        let _ = crate::logs::logs(&live.store, &id, &request, None);
        assert_eq!(
            docker.calls(" logs "),
            ["root compose -p shop logs --tail 5"]
        );
    }

    /// Проекты Podman не управляются программой, которая работает с Docker.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_compose_program_belongs_to_the_shown_runtime() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        docker.mode("closed");
        sh(
            &mut docker.root,
            "printf '#!/bin/sh\nexit 0\n' > /usr/bin/podman; chmod 755 /usr/bin/podman",
        );
        let live = crate::ssh::live_tests::Live::new();
        let id = live.trusted_server_as(2224, "fwpass").id;
        let list = projects::list_projects(&live.store, &id, None);
        sh(&mut docker.root, "rm /usr/bin/podman");
        assert_eq!(list.unwrap().program, None);
        assert!(docker.calls(" compose ").is_empty());
    }

    /// Проект из другой папки с именем запущенного не трогает его контейнеры, а
    /// смена сети, которой в хеше службы не видно, применяется.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_names_and_networks_are_respected() {
        let Some(shop) = Shop::open() else { return };
        let file = |subnet: &str| {
            shop.write(
                "compose.yml",
                &format!("services:\n{WEB}    networks: [n]\nnetworks:\n  n:\n    ipam:\n      config:\n        - subnet: {subnet}\n"),
            );
        };
        file("10.77.1.0/24");
        shop.on("cd /srv/sbx-shop && docker compose up -d");
        let web = || shop.on("docker inspect sbx-shop-web-1 --format '{{.Id}}'");
        let first = web();
        shop.on(&format!(
            "printf %s {} > /data/sbx-far/compose.yml",
            quote_shell(&format!("name: sbx-shop\nservices:\n{DB}{WEB}"))
        ));
        let other = ComposeTarget::File {
            path: "/data/sbx-far/compose.yml".to_string(),
        };
        for action in [ComposeAction::Up, ComposeAction::Rebuild] {
            let refused = shop.act(&other, action, None, |_| {}).unwrap_err();
            assert_eq!(
                (refused.reason, refused.target.as_str()),
                (ComposeReason::Occupied, "sbx-shop")
            );
        }
        assert_eq!(
            shop.read(&other).unwrap_err().reason,
            ComposeReason::Occupied
        );
        assert_eq!(web(), first);

        file("10.77.2.0/24");
        let target = known("sbx-shop");
        assert!(shop.read(&target).unwrap().changes.recreated.is_empty());
        present(shop.act(&target, ComposeAction::Up, None, |_| {}));
        let subnet = "docker network inspect sbx-shop_n -f '{{(index .IPAM.Config 0).Subnet}}'";
        assert_eq!(shop.on(subnet), "10.77.2.0/24");
    }

    /// Действие не теряет настройки из дополнительного файла, а соседний файл
    /// не выдаёт себя за проект.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_keeps_every_file_of_a_project() {
        let Some(shop) = Shop::open() else { return };
        shop.write("compose.yml", &format!("services:\n{WEB}"));
        shop.write(
            "compose.override.yml",
            "services:\n  web:\n    environment:\n      KEPT: \"1\"\n",
        );
        shop.write("prod-compose.yml", &format!("services:\n{WEB}"));
        let file = |name: &str| ComposeTarget::File {
            path: format!("/srv/sbx-shop/{name}"),
        };
        let web = || shop.on("docker inspect sbx-shop-web-1 --format '{{.Id}} {{.Config.Env}}'");
        // Первый запуск — из папки, и дополнительный файл уже прочитан.
        present(shop.act(&file("compose.yml"), ComposeAction::Up, None, |_| {}));
        let first = web();
        assert!(first.contains("KEPT=1"), "{first}");
        present(shop.act(&known("sbx-shop"), ComposeAction::Up, None, |_| {}));
        assert_eq!(web(), first, "nothing changed, nothing is recreated");

        let refused = shop
            .act(&file("prod-compose.yml"), ComposeAction::Down, None, |_| {})
            .unwrap_err();
        assert_eq!(
            (refused.reason, refused.target.as_str()),
            (ComposeReason::Occupied, "sbx-shop")
        );
        assert_eq!(web(), first);
        assert_eq!(shop.list().len(), 1);
    }

    /// Папка проекта на `sbx-docker` и проект, с которым работает тест.
    struct Shop {
        live: crate::ssh::live_tests::Live,
        id: String,
        _turn: std::sync::MutexGuard<'static, ()>,
    }

    impl Shop {
        /// Чистый сервер с пустой папкой `/srv/sbx-shop`; `None` — сервера нет.
        fn open() -> Option<Self> {
            let (live, id, turn) = docker_server()?;
            let shop = Self {
                live,
                id,
                _turn: turn,
            };
            shop.on("rm -rf /srv/sbx-shop /data/sbx-far; mkdir -p /srv/sbx-shop /data/sbx-far");
            Some(shop)
        }

        /// Выполняет команду на сервере и возвращает её вывод.
        fn on(&self, command: &str) -> String {
            with_client(&self.live.store, &self.id, None, |client, _| {
                client.exec_ok(command)
            })
            .unwrap()
            .trim()
            .to_string()
        }

        /// Пишет файл в папку проекта.
        fn write(&self, file: &str, text: &str) {
            self.on(&format!(
                "printf %s {} > {}",
                quote_shell(text),
                quote_shell(&format!("/srv/sbx-shop/{file}"))
            ));
        }

        /// Запущенные проекты.
        fn list(&self) -> Vec<ComposeProject> {
            projects::list_projects(&self.live.store, &self.id, None)
                .unwrap()
                .projects
        }

        /// Сведения о проекте.
        fn read(&self, target: &ComposeTarget) -> Result<ComposeProfile, ComposeFailure> {
            profile::read_profile(&self.live.store, &self.id, target, None).map_err(refusal)
        }

        /// Действие с проектом или службой.
        fn act(
            &self,
            target: &ComposeTarget,
            action: ComposeAction,
            service: Option<&str>,
            change: impl Fn(&mut ComposeActionRequest),
        ) -> Result<ComposeOutcome, ComposeFailure> {
            let mut request = ComposeActionRequest {
                target: target.clone(),
                action,
                service: service.map(str::to_string),
                replicas: None,
                agreed: Vec::new(),
                foretold: true,
            };
            change(&mut request);
            actions::run_action(&self.live.store, &self.id, &request, None).map_err(refusal)
        }
    }

    impl Drop for Shop {
        /// Убирает папки проекта; контейнеры уберёт следующий тест.
        fn drop(&mut self) {
            let _ = with_client(&self.live.store, &self.id, None, |client, _| {
                client.exec("rm -rf /srv/sbx-shop /data/sbx-far")
            });
        }
    }

    /// Отказ с кодом.
    fn refusal(error: String) -> ComposeFailure {
        ComposeFailure::parse(&error).unwrap_or_else(|| panic!("{error}"))
    }

    /// Запущенный проект с этим именем.
    fn known(name: &str) -> ComposeTarget {
        ComposeTarget::Known {
            name: name.to_string(),
        }
    }

    /// Состояния служб одной строкой: `db=exited(3) web=running,running`.
    fn states(project: &ComposeProject) -> String {
        let services = project.services.iter().map(|service| {
            let copies = service.containers.iter().map(|item| {
                let state = format!("{:?}", item.state).to_lowercase();
                item.exit_code
                    .map_or(state.clone(), |code| format!("{state}({code})"))
            });
            format!("{}={}", service.name, copies.collect::<Vec<_>>().join(","))
        });
        services.collect::<Vec<_>>().join(" ")
    }

    /// Проект после удавшегося действия.
    fn present(outcome: Result<ComposeOutcome, ComposeFailure>) -> ComposeProject {
        match outcome {
            Ok(ComposeOutcome::Present { project }) => *project,
            other => panic!("{other:?}"),
        }
    }

    const WEB: &str = "  web:\n    image: alpine:3\n    command: sh -c 'echo from-web; exec sleep 600'\n    stop_grace_period: 0s\n";
    const DB: &str = "  db:\n    image: alpine:3\n    command: sh -c 'echo from-db; exit 3'\n";

    /// Проект узнаётся по контейнерам: под другим именем, в необычном месте и
    /// без разовых запусков. Первый запуск учитывает файлы из `.env`.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_projects_are_found_by_their_containers() {
        let Some(shop) = Shop::open() else { return };
        shop.write("compose.yml", &format!("services:\n{WEB}"));
        shop.write("extra.yml", &format!("services:\n{DB}"));
        shop.write(".env", "COMPOSE_FILE=compose.yml:extra.yml\n");
        let search = files::find_files(&shop.live.store, &shop.id, None).unwrap();
        let folder = search
            .folders
            .iter()
            .find(|folder| folder.directory == "/srv/sbx-shop")
            .unwrap();
        assert!(!search.truncated && folder.others.is_empty());
        let file = ComposeTarget::File {
            path: folder.path.clone(),
        };
        let before = shop.read(&file).unwrap();
        assert_eq!(before.changes.created, ["db", "web"]);
        assert_eq!(before.name.as_deref(), Some("sbx-shop"));
        let started = present(shop.act(&file, ComposeAction::Up, None, |_| {}));
        assert_eq!(states(&started), "db=exited(3) web=running");
        assert_eq!(
            started.files,
            ["/srv/sbx-shop/compose.yml", "/srv/sbx-shop/extra.yml"]
        );
        let twice = shop
            .act(&file, ComposeAction::Up, None, |_| {})
            .unwrap_err();
        assert_eq!(
            (twice.reason, twice.target.as_str()),
            (ComposeReason::Occupied, "sbx-shop")
        );

        shop.on(&format!("cd /data/sbx-far; printf %s {} > compose.yml; docker compose -p staging up -d; docker compose -p staging run -d web sleep 600", quote_shell(&format!("services:\n{WEB}"))));
        let staging = shop
            .list()
            .into_iter()
            .find(|project| project.name == "staging")
            .unwrap();
        assert_eq!(staging.directory.as_deref(), Some("/data/sbx-far"));
        assert_eq!(states(&staging), "web=running");
        let request = serde_json::from_value(
            serde_json::json!({ "source": "compose", "composeProject": "sbx-shop", "lines": 50 }),
        )
        .unwrap();
        let logs = crate::logs::logs(&shop.live.store, &shop.id, &request, None).unwrap();
        assert!(
            logs.contains("from-web") && logs.contains("from-db"),
            "{logs}"
        );
    }

    /// Изменения названы до применения и сверяются ещё раз при выполнении.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_changes_are_told_beforehand() {
        let Some(shop) = Shop::open() else { return };
        let file = |web: &str, more: &str| {
            shop.write(
                "compose.yml",
                &format!("services:\n{WEB}    environment:\n      SECRET: {web}\n  own:\n    image: sbx-own:1\n    command: sleep 600\n    stop_grace_period: 0s\n{more}"),
            );
        };
        shop.on("docker tag alpine:3 sbx-own:1");
        file("hunter2", "");
        shop.on("cd /srv/sbx-shop && docker compose up -d");
        let target = known("sbx-shop");
        let same = shop.read(&target).unwrap();
        assert!(same.changes.predictable);
        assert_eq!(
            same.changes,
            ComposeChanges {
                predictable: true,
                ..ComposeChanges::default()
            }
        );
        let web = same
            .services
            .iter()
            .find(|item| item.name == "web")
            .unwrap();
        assert_eq!(web.environment, ["SECRET"]);
        assert!(!format!("{same:?}").contains("hunter2"));

        // Другие настройки у одной службы и новая служба.
        file("changed", DB);
        let changes = shop.read(&target).unwrap().changes;
        assert_eq!(changes.recreated, ["web"]);
        assert_eq!(changes.created, ["db"]);
        let id = shop.on("docker inspect -f '{{.Id}}' sbx-shop-web-1");
        let refused = shop
            .act(&target, ComposeAction::Up, None, |_| {})
            .unwrap_err();
        assert_eq!(refused.reason, ComposeReason::Changed);
        assert_eq!(refused.changes.unwrap().recreated, ["web"]);
        let rebuilt = shop.act(&target, ComposeAction::Rebuild, None, |_| {});
        assert_eq!(rebuilt.unwrap_err().reason, ComposeReason::Changed);
        assert_eq!(shop.on("docker inspect -f '{{.Id}}' sbx-shop-web-1"), id);

        // Новый образ под прежним именем.
        shop.on("printf 'FROM alpine:3\nLABEL v=2\n' | docker build -q -t sbx-own:1 -");
        let changes = shop.read(&target).unwrap().changes;
        assert_eq!(changes.recreated, ["own", "web"]);
        let agreed = |request: &mut ComposeActionRequest| {
            request.agreed = vec!["own".to_string(), "web".to_string()];
        };
        let after = present(shop.act(&target, ComposeAction::Up, None, agreed));
        assert_eq!(states(&after), "db=exited(3) own=running web=running");
        let changes = shop.read(&target).unwrap().changes;
        assert!(changes.recreated.is_empty(), "{changes:?}");
    }

    /// Действие с одной службой не задевает остальные, а удаление проекта
    /// оставляет тома.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_services_are_managed_apart() {
        let Some(shop) = Shop::open() else { return };
        shop.write(
            "compose.yml",
            &format!("services:\n{WEB}    depends_on: [side]\n    volumes: ['data:/data']\n  side:\n    image: alpine:3\n    command: sleep 600\n    stop_grace_period: 0s\nvolumes:\n  data: {{}}\n"),
        );
        shop.on("cd /srv/sbx-shop && docker compose up -d");
        let target = known("sbx-shop");
        let act = |action, service: Option<&str>| shop.act(&target, action, service, |_| {});
        let stopped = present(act(ComposeAction::Stop, None));
        assert_eq!(states(&stopped), "side=exited(137) web=exited(137)");
        // Сам Compose запустил бы вместе с `web` и `side`.
        let web = present(act(ComposeAction::Start, Some("web")));
        assert_eq!(states(&web), "side=exited(137) web=running");
        let two = shop.act(&target, ComposeAction::Scale, Some("web"), |request| {
            request.replicas = Some(2);
        });
        assert_eq!(
            states(&present(two)),
            "side=exited(137) web=running,running"
        );
        assert_eq!(shop.read(&target).unwrap().changes.reduced, ["web"]);
        let reduced = act(ComposeAction::Up, None).unwrap_err();
        assert_eq!(reduced.reason, ComposeReason::Changed);
        let restarted = present(act(ComposeAction::Restart, Some("web")));
        assert_eq!(states(&restarted), "side=exited(137) web=running,running");
        let gone = act(ComposeAction::Stop, Some("nobody")).unwrap_err();
        assert_eq!(gone.reason, ComposeReason::NotFound);
        assert_eq!(act(ComposeAction::Down, None), Ok(ComposeOutcome::Gone));
        assert_eq!(shop.on("docker volume ls -q"), "sbx-shop_data");
        let gone = act(ComposeAction::Stop, None).unwrap_err();
        assert_eq!(gone.reason, ComposeReason::NotFound);
    }

    /// Проект с испорченным или исчезнувшим файлом виден, причина названа, и
    /// остановить его можно; неудачная сборка показывает своё сообщение.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_compose_broken_projects_stay_manageable() {
        let Some(shop) = Shop::open() else { return };
        shop.write("compose.yml", &format!("services:\n{WEB}"));
        shop.on("cd /srv/sbx-shop && docker compose up -d");
        let target = known("sbx-shop");
        shop.write("compose.yml", "services:\n  web:\n    image: [\n");
        let broken = shop.read(&target).unwrap_err();
        assert_eq!(broken.reason, ComposeReason::InvalidFile);
        assert!(broken.detail.contains("yaml"), "{}", broken.detail);
        let up = shop.act(&target, ComposeAction::Up, None, |_| {});
        assert_eq!(up.unwrap_err().reason, ComposeReason::InvalidFile);
        let stopped = present(shop.act(&target, ComposeAction::Stop, None, |_| {}));
        assert_eq!(states(&stopped), "web=exited(137)");

        shop.on("rm /srv/sbx-shop/compose.yml");
        let missing = shop.read(&target).unwrap_err();
        assert_eq!(
            (missing.reason, missing.target.as_str()),
            (ComposeReason::NoFile, "/srv/sbx-shop/compose.yml")
        );
        let started = present(shop.act(&target, ComposeAction::Start, None, |_| {}));
        assert_eq!(states(&started), "web=running");
        let down = shop.act(&target, ComposeAction::Down, None, |_| {});
        assert_eq!(down, Ok(ComposeOutcome::Gone));

        let file = ComposeTarget::File {
            path: "/srv/sbx-shop/compose.yml".to_string(),
        };
        let no_file = shop.read(&file).unwrap_err();
        assert_eq!(no_file.reason, ComposeReason::NoFile);
        shop.write(
            "compose.yml",
            "services:\n  web:\n    image: alpine:3\n    environment:\n      P: ${SBX_NOPE:?set it}\n",
        );
        let unset = shop.read(&file).unwrap_err();
        assert!(unset.detail.contains("set it"), "{}", unset.detail);
        shop.write(
            "Dockerfile",
            "FROM alpine:3\nRUN echo Permission denied; false\n",
        );
        shop.write(
            "compose.yml",
            &format!("services:\n{WEB}  made:\n    build: .\n"),
        );
        let failed = shop
            .act(&file, ComposeAction::Rebuild, None, |_| {})
            .unwrap_err();
        assert_eq!(failed.reason, ComposeReason::Failed);
        assert!(
            failed.detail.contains("failed to solve"),
            "{}",
            failed.detail
        );
        assert!(failed.project.is_none());
    }
}
