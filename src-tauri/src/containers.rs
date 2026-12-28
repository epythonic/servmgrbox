//! Раздел «Контейнеры»: контейнеры, образы, тома и сети Docker или Podman.
//!
//! Программу и нужные ей права определяет `container_runtime.rs`.

pub mod actions;
pub mod create;
pub mod lists;
pub mod profile;

mod models;

pub(crate) use self::models::*;
use crate::container_runtime;
use crate::server_call::ServerCall;
use crate::ssh::with_client;
use crate::AppError;

/// Команда для терминала внутри контейнера и найденная в нём оболочка.
pub fn container_exec(call: &ServerCall, container: &str) -> Result<ContainerExec, AppError> {
    actions::check_name(container)?;
    with_client(call, |client, profile| {
        let (command, shell) =
            container_runtime::terminal_command(client, profile, &call.store, container)?;
        Ok(ContainerExec {
            command,
            shell: shell.to_string(),
        })
    })
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::app_error::Refusal;
    use crate::container_failure::{ContainerFailure, ContainerReason};
    use crate::container_items::{Container, ContainerHealth, ContainerState};
    use crate::container_runtime::live_tests::FakeDocker;
    use crate::remote_write::live_tests::firewall_server_turn;
    use crate::ssh::live_tests::{docker_server, fw_server};

    /// Контейнер создаётся один раз с нужными правами, даже если программа в
    /// нём написала «Permission denied».
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_container_is_created_only_once() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        let draft = ContainerDraft {
            image: "app".to_string(),
            command: "write".to_string(),
            ..ContainerDraft::default()
        };
        let live = crate::ssh::live_tests::Live::new();
        for (mode, user, runs_as) in [
            ("open", "fwadmin", "fwadmin"),
            ("closed", "fwadmin", "root"),
            ("closed", "fwpass", "root"),
        ] {
            docker.mode(mode);
            let id = live.trusted_server_as(2224, user).id;
            let failure = refused(create::create_container(
                &ServerCall::new(&live.store, &id),
                &draft,
            ));
            assert_eq!(failure.reason, ContainerReason::Failed);
            assert_eq!(
                failure.detail, "sh: /data: Permission denied",
                "{mode} {user}"
            );
            assert_eq!(
                docker.calls(" run "),
                [format!("{runs_as} run -d -- app write")]
            );
        }

        // Служба не отвечает: действие не запускается.
        docker.mode("stopped");
        let id = live.trusted_server_as(2224, "fwshell").id;
        let failure = refused(create::create_container(
            &ServerCall::new(&live.store, &id),
            &draft,
        ));
        assert_eq!(failure.reason, ContainerReason::Unavailable);
        assert!(
            failure.detail.contains("failed to connect"),
            "{}",
            failure.detail
        );
        assert!(docker.calls(" run ").is_empty());
    }

    /// Выполняет команду на сервере с Docker и возвращает её вывод.
    fn on(live: &crate::ssh::live_tests::Live, id: &str, command: &str) -> String {
        with_client(&ServerCall::new(&live.store, id), |client, _| {
            client.exec_ok(command)
        })
        .unwrap()
        .trim()
        .to_string()
    }

    /// Причина отказа.
    fn refused<T: std::fmt::Debug>(result: Result<T, AppError>) -> ContainerFailure {
        let error = result.unwrap_err();
        ContainerFailure::of(&error)
            .cloned()
            .unwrap_or_else(|| panic!("{error}"))
    }

    /// Контейнер после удавшегося действия.
    fn present(result: Result<ContainerOutcome, AppError>) -> Container {
        match result {
            Ok(ContainerOutcome::Present { container }) => *container,
            other => panic!("{other:?}"),
        }
    }

    /// Состояния, порядок действий и их итоги на настоящем Docker.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_actions_tell_how_they_ended() {
        let Some((live, id, _turn)) = docker_server() else {
            return;
        };
        let call = &ServerCall::new(&live.store, &id);
        let act = |name: &str, action| actions::run_container_action(call, name, action);
        on(&live, &id, "docker run -d --name loop --restart always alpine:3 sh -c 'exit 3'; docker run -d --name slow --stop-timeout 40 alpine:3 sh -c 'trap : TERM; while :; do sleep 1; done'; docker create --name brief alpine:3 sh -c 'exit 7'; docker run -d --name sick --health-cmd 'exit 1' --health-interval 1s --health-retries 1 --label com.docker.compose.project=shop alpine:3 sleep 600; sleep 4");
        let list = lists::list_containers(call).unwrap();
        assert_eq!((list.runtime.as_str(), list.truncated), ("docker", false));
        let find = |name: &str| list.items.iter().find(|item| item.name == name).unwrap();
        assert_eq!(
            (find("loop").state, find("loop").exit_code),
            (ContainerState::Restarting, Some(3))
        );
        assert_eq!(find("brief").state, ContainerState::Created);
        assert_eq!(find("sick").health, Some(ContainerHealth::Unhealthy));
        assert_eq!(find("sick").project.as_deref(), Some("shop"));
        assert!(find("sick").started_at.is_some());

        // Падающий по кругу останавливается, а сразу завершившийся назван с кодом.
        let stopped = present(act("loop", ContainerAction::Stop));
        assert_eq!(stopped.state, ContainerState::Exited);
        let brief = present(act("brief", ContainerAction::Start));
        assert_eq!(
            (brief.state, brief.exit_code),
            (ContainerState::Exited, Some(7))
        );
        let sick = find("sick").id.clone();
        let paused = present(act(&sick, ContainerAction::Pause));
        assert_eq!(paused.state, ContainerState::Paused);
        let resumed = present(act(&sick, ContainerAction::Unpause));
        assert_eq!(resumed.state, ContainerState::Running);

        // Работающий не удаляется, остановленный исчезает, второго раза нет.
        let busy = refused(act("sick", ContainerAction::Remove));
        assert_eq!(busy.reason, ContainerReason::InUse);
        assert_eq!(busy.container.unwrap().state, ContainerState::Running);
        assert_eq!(
            act("brief", ContainerAction::Remove),
            Ok(ContainerOutcome::Gone)
        );
        let gone = refused(act("brief", ContainerAction::Start));
        assert_eq!(gone.reason, ContainerReason::NotFound);

        // Остановка молчит 40 секунд, дольше обычного срока команды, а чтения
        // экранов тем временем идут.
        std::thread::scope(|scope| {
            let stop = scope.spawn(|| act("slow", ContainerAction::Stop));
            std::thread::sleep(std::time::Duration::from_secs(2));
            let started = std::time::Instant::now();
            lists::list_containers(call).unwrap();
            assert!(started.elapsed().as_secs() < 10);
            assert!(!stop.is_finished());
            let slow = present(stop.join().unwrap());
            assert_eq!(slow.state, ContainerState::Exited);
        });
    }

    /// Создаёт контейнер из `alpine:3` с полями, которые задаёт `change`.
    fn create_with(
        call: &ServerCall,
        change: impl Fn(&mut ContainerDraft),
    ) -> Result<ContainerOutcome, AppError> {
        let mut draft = ContainerDraft {
            image: "alpine:3".to_string(),
            ..ContainerDraft::default()
        };
        change(&mut draft);
        create::create_container(call, &draft)
    }

    /// Создание: точка входа получает команду как есть, занятое имя и занятый порт
    /// названы, секретов в сведениях нет, а строки stderr в журнале есть.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_containers_are_created_and_described() {
        let Some((live, id, _turn)) = docker_server() else {
            return;
        };
        on(
            &live,
            &id,
            "printf 'FROM alpine:3\nENTRYPOINT [\"echo\",\"app\"]\n' | docker build -q -t app:1 -",
        );
        let call = &ServerCall::new(&live.store, &id);
        let echo = present(create_with(call, |it| {
            it.image = "app:1".to_string();
            it.name = "echo".to_string();
            it.command = "--port '80 81'".to_string();
        }));
        assert_eq!(
            (echo.state, echo.exit_code),
            (ContainerState::Exited, Some(0))
        );
        let read = |name: &str| profile::read_container(call, name);
        assert_eq!(read("echo").unwrap().journal.unwrap(), ["app --port 80 81"]);

        let web = present(create_with(call, |it| {
            it.name = "web".to_string();
            it.command = "sh -c 'echo out; echo err >&2; sleep 600'".to_string();
            it.ports = vec!["127.0.0.1:9000:80".to_string()];
            it.environment = vec!["SECRET=hunter2".to_string()];
            it.volumes = vec!["data:/data".to_string()];
            it.restart_policy = RestartPolicy::UnlessStopped;
            it.memory = "64m".to_string();
            it.cpus = "0.5".to_string();
        }));
        assert_eq!(web.state, ContainerState::Running);
        assert_eq!(web.ports, ["127.0.0.1:9000->80/tcp"]);
        assert_eq!(web.restart_policy.as_deref(), Some("unless-stopped"));
        assert!(!web.auto_remove);
        let details = read("web").unwrap();
        let journal = details.journal.clone().unwrap();
        assert!(journal.contains(&"out".to_string()) && journal.contains(&"err".to_string()));
        assert_eq!(details.environment, ["PATH", "SECRET"]);
        assert!(!serde_json::to_string(&details).unwrap().contains("hunter2"));
        assert_eq!(
            (details.memory_limit_bytes, details.cpu_limit.as_deref()),
            (Some(67_108_864), Some("0.5"))
        );
        assert_eq!(details.mounts[0].source, "data");
        let whole = profile::inspect_resource(call, ResourceKind::Container, "web").unwrap();
        assert!(whole.contains("hunter2"));
        let load = lists::read_load(call).unwrap();
        assert_eq!(load.len(), 1);
        assert!(web.id.starts_with(&load[0].id) && load[0].memory_usage_bytes.is_some());

        let taken = refused(create_with(call, |it| it.name = "web".to_string()));
        assert_eq!(taken.reason, ContainerReason::NameTaken);
        // Порт занят: программа создала контейнер, но не запустила.
        let clash = refused(create_with(call, |it| {
            it.name = "clash".to_string();
            it.ports = vec!["127.0.0.1:9000:80".to_string()];
        }));
        assert_eq!(clash.reason, ContainerReason::Failed);
        assert!(clash.detail.contains("9000"), "{}", clash.detail);
        assert_eq!(clash.container.unwrap().state, ContainerState::Created);
    }

    /// Контейнеры, которые кончаются сами: разовый удаляет себя, длинный журнал
    /// приходит концом, а нехватка памяти названа.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_short_lived_containers_tell_how_they_ended() {
        let Some((live, id, _turn)) = docker_server() else {
            return;
        };
        let call = &ServerCall::new(&live.store, &id);
        // Разовая задача удаляет себя сама.
        assert_eq!(
            create_with(call, |it| {
                it.command = "true".to_string();
                it.remove_on_exit = true;
            }),
            Ok(ContainerOutcome::Gone)
        );

        // Работающий с той же отметкой виден заранее, а остановка его удаляет.
        let brief = present(create_with(call, |it| {
            it.name = "brief".to_string();
            it.command = "sleep 600".to_string();
            it.remove_on_exit = true;
        }));
        assert!(brief.auto_remove);
        let act = |action| actions::run_container_action(call, "brief", action);
        assert!(
            matches!(act(ContainerAction::Restart), Ok(ContainerOutcome::Present { container }) if container.auto_remove)
        );
        assert!(!matches!(
            act(ContainerAction::Stop).unwrap(),
            ContainerOutcome::Unknown { .. }
        ));
        std::thread::sleep(std::time::Duration::from_secs(1));
        let gone = act(ContainerAction::Start).unwrap_err();
        assert_eq!(
            ContainerFailure::of(&gone).unwrap().reason,
            ContainerReason::NotFound
        );

        let chatty = present(create_with(call, |it| {
            it.name = "chatty".to_string();
            it.command = "sh -c 'i=0; while [ $i -lt 200 ]; do head -c 12000 /dev/zero | tr \\\\0 x; echo; i=$((i+1)); done; echo the-last-line'".to_string();
        }));
        assert_eq!(chatty.exit_code, Some(0));
        let details = profile::read_container(call, "chatty").unwrap();
        let journal = details.journal.unwrap();
        assert_eq!(journal.last().map(String::as_str), Some("the-last-line"));
        let greedy = present(create_with(call, |it| {
            it.command = "tail /dev/zero".to_string();
            it.memory = "12m".to_string();
        }));
        assert_eq!((greedy.exit_code, greedy.out_of_memory), (Some(137), true));
    }

    /// Программа всё сделала, а состояние после неё не прочиталось: это не
    /// отказ, иначе пользователь создал бы второй контейнер.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_a_lost_state_is_not_a_failed_action() {
        let Some((live, id, _turn)) = docker_server() else {
            return;
        };
        // Подмена стоит в PATH раньше настоящей программы и перестаёт отвечать
        // на `ps` после создания.
        on(&live, &id, "rm -f /tmp/deaf; printf '#!/bin/sh\\n[ \"$1\" != ps ] || [ ! -e /tmp/deaf ] || { echo \"daemon is busy\" >&2; exit 1; }\\n/usr/local/bin/docker \"$@\"; code=$?\\n[ \"$1\" != run ] || touch /tmp/deaf\\nexit $code\\n' > /usr/local/sbin/docker; chmod 755 /usr/local/sbin/docker; command -v docker");
        let draft = ContainerDraft {
            image: "alpine:3".to_string(),
            command: "sleep 600".to_string(),
            ..ContainerDraft::default()
        };
        let created = create::create_container(&ServerCall::new(&live.store, &id), &draft);
        let count = on(
            &live,
            &id,
            "rm -f /usr/local/sbin/docker /tmp/deaf; /usr/local/bin/docker ps -q | wc -l",
        );
        assert!(
            matches!(&created, Ok(ContainerOutcome::Unknown { detail }) if detail.contains("daemon is busy")),
            "{created:?}"
        );
        assert_eq!(count, "1");
    }

    /// Образы, тома и сети: одна метка из двух, занятое имя, используемый и
    /// исчезнувший ресурс.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_resources_are_created_and_removed() {
        let Some((live, id, _turn)) = docker_server() else {
            return;
        };
        on(
            &live,
            &id,
            "printf 'FROM alpine:3\nLABEL a=1\n' | docker build -q -t two:1 -t two:2 -",
        );
        let call = &ServerCall::new(&live.store, &id);
        let remove = |kind, name: &str| actions::remove_resource(call, kind, name);
        let create = |kind, name: &str| actions::create_resource(call, kind, name);
        remove(ResourceKind::Image, "two:1").unwrap();
        let images = lists::list_images(call).unwrap().items;
        let tags = images
            .iter()
            .filter(|image| image.repository.as_deref() == Some("two"))
            .map(|image| image.tag.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(tags, [Some("2")]);
        assert!(images
            .iter()
            .all(|image| image.size_bytes.is_some() && image.created_at.is_some()));
        assert_eq!(
            refused(remove(ResourceKind::Image, "two:1")).reason,
            ContainerReason::NotFound
        );
        remove(ResourceKind::Image, "two:2").unwrap();

        for kind in [ResourceKind::Volume, ResourceKind::Network] {
            create(kind, "shop").unwrap();
            assert_eq!(
                refused(create(kind, "shop")).reason,
                ContainerReason::NameTaken
            );
        }
        on(
            &live,
            &id,
            "docker run -d --name user -v shop:/data --network shop alpine:3 sleep 600",
        );
        let volumes = lists::list_volumes(call).unwrap().items;
        assert!(volumes[0].in_use == Some(true) && volumes[0].mountpoint.is_some());
        for kind in [ResourceKind::Volume, ResourceKind::Network] {
            let failure = refused(remove(kind, "shop"));
            assert_eq!(failure.reason, ContainerReason::InUse);
            assert!(!failure.detail.is_empty());
        }
        on(&live, &id, "docker rm -f user");
        let volumes = lists::list_volumes(call).unwrap().items;
        assert_eq!(volumes[0].in_use, Some(false));
        for kind in [ResourceKind::Volume, ResourceKind::Network] {
            remove(kind, "shop").unwrap();
            assert_eq!(
                refused(remove(kind, "shop")).reason,
                ContainerReason::NotFound
            );
        }
        let networks = lists::list_networks(call).unwrap().items;
        assert_eq!(networks.len(), 3);
        assert!(networks.iter().all(|network| network.builtin));
        // Реестра под этим адресом нет: отказ программы с её сообщением.
        let failure = refused(actions::pull_image(call, "127.0.0.1:1/none:1"));
        assert_eq!(failure.reason, ContainerReason::Failed);
        assert!(!failure.detail.is_empty());
    }

    /// Нет Docker и Podman — отказ с кодом, а не текст.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_server_without_containers_says_so() {
        let _turn = firewall_server_turn();
        let (live, id) = fw_server();
        let failure =
            refused(lists::list_containers(&ServerCall::new(&live.store, &id)).map(|_| ()));
        assert_eq!(
            (failure.reason, failure.detail.as_str()),
            (ContainerReason::Unavailable, "")
        );
    }
}
