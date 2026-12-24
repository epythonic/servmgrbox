//! Раздел «Контейнеры»: контейнеры, образы, тома и сети Docker или Podman.
//!
//! Программу и нужные ей права определяет `container_runtime.rs`.

pub mod actions;
pub mod create;
pub mod lists;
pub mod profile;

use self::lists::{json_text, json_text_any, parse_pair_sizes, parse_percent};
use crate::container_runtime;
use crate::container_runtime::run_container_log_command;
use crate::models::*;
use crate::paging::{page, page_limit};
use crate::ssh::{
    command_error, quote_shell, with_client, with_long_work_client, ContainerRuntime,
    COMMAND_TIMEOUT, LONG_COMMAND_TIMEOUT,
};
use crate::storage::Store;
use serde_json::Value;

/// Предел вывода `DOCKER_COLLECTION_SCRIPT`.
const MAX_DOCKER_PAGE_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
/// Строка перед списком ресурсов в выводе `DOCKER_COLLECTION_SCRIPT`.
const DOCKER_ITEMS_MARKER: &str = "__SERVMGRBOX_DOCKER_ITEMS_V1__";
/// Строка перед нагрузкой контейнеров там же.
const DOCKER_STATS_MARKER: &str = "__SERVMGRBOX_DOCKER_STATS_V1__";
/// Скрипт, который читает страницу ресурсов.
const DOCKER_COLLECTION_SCRIPT: &str = include_str!("scripts/container_list.sh");

/// Страница контейнеров, образов, томов или сетей. К контейнерам добавляется их
/// текущая нагрузка.
pub fn docker_snapshot(
    store: &Store,
    server_id: &str,
    section: &str,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<DockerPage, String> {
    if !["containers", "images", "volumes", "networks"].contains(&section) {
        return Err("Unknown Docker section".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = container_runtime::detect(client)?;
        let limit = page_limit(limit);
        let (items_output, stats_output) =
            docker_collection(client, profile, store, &runtime, section, offset, limit)?;
        let mut result = DockerPage {
            runtime: runtime.program.clone(),
            section: section.to_string(),
            containers: Vec::new(),
            images: Vec::new(),
            volumes: Vec::new(),
            networks: Vec::new(),
            has_more: false,
        };
        match section {
            "containers" => {
                let container_page = page(parse_docker_containers(&items_output), limit);
                let stats = parse_docker_stats(&stats_output);
                result.containers = container_page
                    .items
                    .into_iter()
                    .map(|mut container| {
                        if let Some(stat) = stats
                            .iter()
                            .find(|stat| stat.id == container.id || stat.name == container.name)
                        {
                            container.cpu_percent = stat.cpu_percent;
                            container.memory_usage_bytes = stat.memory_usage_bytes;
                            container.memory_limit_bytes = stat.memory_limit_bytes;
                            container.memory_percent = stat.memory_percent;
                            container.network_rx_bytes = stat.network_rx_bytes;
                            container.network_tx_bytes = stat.network_tx_bytes;
                            container.block_read_bytes = stat.block_read_bytes;
                            container.block_write_bytes = stat.block_write_bytes;
                        }
                        container
                    })
                    .collect();
                result.has_more = container_page.has_more;
            }
            "images" => {
                let items = page(parse_docker_images(&items_output), limit);
                result.images = items.items;
                result.has_more = items.has_more;
            }
            "volumes" => {
                let items = page(parse_docker_volumes(&items_output), limit);
                result.volumes = items.items;
                result.has_more = items.has_more;
            }
            "networks" => {
                let items = page(parse_docker_networks(&items_output), limit);
                result.networks = items.items;
                result.has_more = items.has_more;
            }
            _ => unreachable!(),
        }
        Ok(result)
    })
}

/// Действие с контейнером, образом, томом или сетью; запускается один раз.
pub fn docker_action(
    store: &Store,
    server_id: &str,
    action: &str,
    target: &str,
    operation_id: Option<&str>,
) -> Result<(), String> {
    if ![
        "start",
        "stop",
        "restart",
        "pause",
        "unpause",
        "rm",
        "rmi",
        "volume-rm",
        "network-rm",
        "volume-create",
        "network-create",
    ]
    .contains(&action)
    {
        return Err("Unsupported Docker action".to_string());
    }
    if target.trim().is_empty() {
        return Err("Choose a Docker resource first".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = container_runtime::detect(client)?;
        let program = &runtime.program;
        let command = match action {
            "volume-create" => format!("{program} volume create {}", quote_shell(target)),
            "network-create" => format!("{program} network create {}", quote_shell(target)),
            "volume-rm" => format!("{program} volume rm {}", quote_shell(target)),
            "network-rm" => format!("{program} network rm {}", quote_shell(target)),
            "rmi" => format!("{program} image rm {}", quote_shell(target)),
            "rm" => format!("{program} rm {}", quote_shell(target)),
            _ => format!("{program} {action} {}", quote_shell(target)),
        };
        let output = container_runtime::run(
            client,
            profile,
            store,
            &runtime,
            &command,
            None,
            COMMAND_TIMEOUT,
        )?;
        if output.exit_code == 0 {
            Ok(())
        } else {
            Err(command_error(&output))
        }
    })
}

/// Команда для терминала внутри контейнера и найденная в нём оболочка.
pub fn container_exec(
    store: &Store,
    server_id: &str,
    container: &str,
    operation_id: Option<&str>,
) -> Result<ContainerExec, String> {
    actions::check_name(container)?;
    with_client(store, server_id, operation_id, |client, profile| {
        let (command, shell) =
            container_runtime::terminal_command(client, profile, store, container)?;
        Ok(ContainerExec {
            command,
            shell: shell.to_string(),
        })
    })
}

/// Описание ресурса в том виде, в каком его печатает `inspect`.
pub fn docker_inspect(
    store: &Store,
    server_id: &str,
    target: &str,
    kind: &str,
    operation_id: Option<&str>,
) -> Result<String, String> {
    if target.trim().is_empty() {
        return Err("Choose a Docker resource first".to_string());
    }
    let kind = match kind {
        "container" | "image" | "volume" | "network" => kind,
        _ => return Err("Unsupported Docker resource".to_string()),
    };
    with_client(store, server_id, operation_id, |client, profile| {
        let runtime = container_runtime::detect(client)?;
        let program = &runtime.program;
        let command = if kind == "container" {
            format!("{program} inspect {}", quote_shell(target))
        } else {
            format!("{program} {kind} inspect {}", quote_shell(target))
        };
        run_container_log_command(client, profile, store, &runtime, &command)
    })
}

/// Скачивает образ и возвращает вывод программы.
pub fn docker_pull(
    store: &Store,
    server_id: &str,
    image: &str,
    operation_id: Option<&str>,
) -> Result<String, String> {
    if image.trim().is_empty() {
        return Err("Enter an image name".to_string());
    }
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let runtime = container_runtime::detect(client)?;
        let command = format!("{} pull {}", runtime.program, quote_shell(image));
        // На медленном канале загрузка образа может молчать минутами.
        let output = container_runtime::run(
            client,
            profile,
            store,
            &runtime,
            &command,
            None,
            LONG_COMMAND_TIMEOUT,
        )?;
        if output.exit_code == 0 {
            Ok(output.stdout)
        } else {
            Err(command_error(&output))
        }
    })
}

/// Создаёт и запускает контейнер; возвращает вывод программы.
pub fn docker_create(
    store: &Store,
    server_id: &str,
    input: &DockerCreateInput,
    operation_id: Option<&str>,
) -> Result<String, String> {
    if input.image.trim().is_empty() {
        return Err("Enter a Docker image".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        create_container(client, profile, store, input)
    })
}

/// Создаёт и запускает контейнер одной командой `run`; она выполняется не
/// больше одного раза.
fn create_container(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    input: &DockerCreateInput,
) -> Result<String, String> {
    let runtime = container_runtime::detect(client)?;
    let mut command = format!("{} run", runtime.program);
    if input.detached {
        command.push_str(" -d");
    }
    if input.remove_on_exit {
        command.push_str(" --rm");
    }
    if let Some(name) = input
        .name
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        command.push_str(&format!(" --name {}", quote_shell(name)));
    }
    if let Some(policy) = input
        .restart_policy
        .as_deref()
        .filter(|value| ["no", "always", "unless-stopped", "on-failure"].contains(value))
    {
        command.push_str(&format!(" --restart {}", quote_shell(policy)));
    }
    if let Some(memory) = input
        .memory_limit
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        command.push_str(&format!(" --memory {}", quote_shell(memory)));
    }
    if let Some(cpu) = input
        .cpu_limit
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        command.push_str(&format!(" --cpus {}", quote_shell(cpu)));
    }
    for port in &input.ports {
        if !port.trim().is_empty() {
            command.push_str(&format!(" -p {}", quote_shell(port)));
        }
    }
    for env in &input.environment {
        if !env.trim().is_empty() {
            command.push_str(&format!(" -e {}", quote_shell(env)));
        }
    }
    for volume in &input.volumes {
        if !volume.trim().is_empty() {
            command.push_str(&format!(" -v {}", quote_shell(volume)));
        }
    }
    for network in &input.networks {
        if !network.trim().is_empty() {
            command.push_str(&format!(" --network {}", quote_shell(network)));
        }
    }
    command.push_str(&format!(" {}", quote_shell(&input.image)));
    if let Some(command_text) = input
        .command
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        command.push_str(&format!(" sh -lc {}", quote_shell(command_text)));
    }
    let output = container_runtime::run(
        client,
        profile,
        store,
        &runtime,
        &command,
        None,
        COMMAND_TIMEOUT,
    )?;
    if output.exit_code == 0 {
        Ok(output.stdout.trim().to_string())
    } else {
        let error = command_error(&output);
        if input
            .command
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
            && output.exit_code == 127
        {
            Err(format!(
                    "The image could not run the requested command through sh (exit status 127). It may be a shell-less/distroless image. Runtime detail: {error}"
                ))
        } else {
            Err(error)
        }
    }
}

/// Читает страницу ресурсов Docker или Podman одним скриптом: список и, для
/// контейнеров, нагрузку.
fn docker_collection(
    client: &mut crate::ssh::SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    section: &str,
    offset: usize,
    limit: usize,
) -> Result<(String, String), String> {
    let offset = offset.to_string();
    let limit = limit.to_string();
    let output = container_runtime::run_script(
        client,
        profile,
        store,
        runtime,
        DOCKER_COLLECTION_SCRIPT,
        &[&runtime.program, section, &offset, &limit],
        MAX_DOCKER_PAGE_OUTPUT_BYTES,
    )?;
    let (items, stats) = parse_docker_collection(&output)?;
    Ok((items.to_string(), stats.to_string()))
}

/// Делит вывод скрипта на список и нагрузку. Ошибка, если пришло не всё.
fn parse_docker_collection(output: &str) -> Result<(&str, &str), String> {
    let items_start = output
        .strip_prefix(DOCKER_ITEMS_MARKER)
        .and_then(|value| value.strip_prefix('\n'))
        .ok_or_else(|| "The container runtime returned an invalid resource response".to_string())?;
    let stats_marker = format!("\n{DOCKER_STATS_MARKER}\n");
    items_start
        .split_once(&stats_marker)
        .ok_or_else(|| "The container runtime returned an incomplete resource response".to_string())
}

/// Контейнеры из строк JSON; строки, которые не JSON, пропускаются.
fn parse_docker_containers(output: &str) -> Vec<ContainerInfo> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            Some(ContainerInfo {
                id: json_text_any(&value, &["ID", "Id"]),
                name: json_text_any(&value, &["Names", "Name"]),
                image: json_text(&value, "Image"),
                state: json_text(&value, "State"),
                status: json_text(&value, "Status"),
                ports: json_text(&value, "Ports"),
                cpu_percent: None,
                memory_usage_bytes: None,
                memory_limit_bytes: None,
                memory_percent: None,
                network_rx_bytes: None,
                network_tx_bytes: None,
                block_read_bytes: None,
                block_write_bytes: None,
            })
        })
        .collect()
}

/// Нагрузка контейнеров из строк JSON. Заполняются только имя, идентификатор и
/// числа.
fn parse_docker_stats(output: &str) -> Vec<ContainerInfo> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            let mem = json_text(&value, "MemUsage");
            let net = json_text(&value, "NetIO");
            let block = json_text(&value, "BlockIO");
            let (memory_usage_bytes, memory_limit_bytes) = parse_pair_sizes(&mem);
            let (network_rx_bytes, network_tx_bytes) = parse_pair_sizes(&net);
            let (block_read_bytes, block_write_bytes) = parse_pair_sizes(&block);
            Some(ContainerInfo {
                id: json_text_any(&value, &["ID", "Id"]),
                name: json_text_any(&value, &["Name", "Names"]),
                image: String::new(),
                state: String::new(),
                status: String::new(),
                ports: String::new(),
                cpu_percent: parse_percent(&json_text_any(&value, &["CPUPerc", "CPU"])),
                memory_usage_bytes,
                memory_limit_bytes,
                memory_percent: parse_percent(&json_text(&value, "MemPerc")),
                network_rx_bytes,
                network_tx_bytes,
                block_read_bytes,
                block_write_bytes,
            })
        })
        .collect()
}

/// Образы из строк JSON.
fn parse_docker_images(output: &str) -> Vec<DockerImage> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            Some(DockerImage {
                id: json_text_any(&value, &["ID", "Id"]),
                repository: json_text(&value, "Repository"),
                tag: json_text(&value, "Tag"),
                size: json_text(&value, "Size"),
                created: json_text_any(&value, &["CreatedSince", "CreatedAt", "Created"]),
            })
        })
        .collect()
}

/// Тома из строк JSON.
fn parse_docker_volumes(output: &str) -> Vec<DockerVolume> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            Some(DockerVolume {
                name: json_text(&value, "Name"),
                driver: json_text(&value, "Driver"),
                mountpoint: String::new(),
            })
        })
        .collect()
}

/// Сети из строк JSON.
fn parse_docker_networks(output: &str) -> Vec<DockerNetwork> {
    output
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            Some(DockerNetwork {
                id: json_text_any(&value, &["ID", "Id"]),
                name: json_text(&value, "Name"),
                driver: json_text(&value, "Driver"),
                scope: json_text(&value, "Scope"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ скрипта принимается, только если дошли обе части.
    #[test]
    fn the_collection_needs_both_parts() {
        let output = "__SERVMGRBOX_DOCKER_ITEMS_V1__\n{\"a\":1}\n{\"a\":2}\n__SERVMGRBOX_DOCKER_STATS_V1__\n{\"b\":1}\n";
        assert_eq!(
            parse_docker_collection(output),
            Ok(("{\"a\":1}\n{\"a\":2}", "{\"b\":1}\n"))
        );
        assert_eq!(
            parse_docker_collection(
                "__SERVMGRBOX_DOCKER_ITEMS_V1__\n\n__SERVMGRBOX_DOCKER_STATS_V1__\n"
            ),
            Ok(("", ""))
        );
        assert!(parse_docker_collection("__SERVMGRBOX_DOCKER_ITEMS_V1__\n{}").is_err());
        assert!(parse_docker_collection("motd\n").is_err());
    }

    /// Контейнеры и нагрузка из ответов Docker; чужие строки пропускаются.
    #[test]
    fn containers_and_their_load_are_read() {
        let containers = parse_docker_containers(
            "WARNING: text\n{\"ID\":\"093d1a2ce470\",\"Image\":\"alpine:latest\",\"Names\":\"web\",\"Ports\":\"0.0.0.0:2224-\\u003e22/tcp\",\"State\":\"running\",\"Status\":\"Up About an hour\"}\n",
        );
        assert_eq!(containers.len(), 1);
        let container = &containers[0];
        assert_eq!(container.id, "093d1a2ce470");
        assert_eq!(container.name, "web");
        assert_eq!(container.image, "alpine:latest");
        assert_eq!(container.ports, "0.0.0.0:2224->22/tcp");
        assert_eq!(container.state, "running");
        assert_eq!(container.status, "Up About an hour");
        let stats = parse_docker_stats(
            "{\"BlockIO\":\"10.9MB / 66.2MB\",\"CPUPerc\":\"1.50%\",\"ID\":\"093d1a2ce470\",\"MemPerc\":\"0.23%\",\"MemUsage\":\"13.5MiB / 5.764GiB\",\"Name\":\"web\",\"NetIO\":\"33.1MB / 1.55MB\"}\n",
        );
        let load = &stats[0];
        assert_eq!(
            (load.id.as_str(), load.name.as_str()),
            ("093d1a2ce470", "web")
        );
        assert_eq!(
            (load.cpu_percent, load.memory_percent),
            (Some(1.5), Some(0.23))
        );
        assert_eq!(load.memory_usage_bytes, Some(14_155_776));
        assert_eq!(load.memory_limit_bytes, Some(6_189_047_873));
        assert_eq!(load.network_rx_bytes, Some(33_100_000));
        assert_eq!(load.network_tx_bytes, Some(1_550_000));
        assert_eq!(load.block_read_bytes, Some(10_900_000));
        assert_eq!(load.block_write_bytes, Some(66_200_000));
    }

    /// Образы, тома и сети.
    #[test]
    fn images_volumes_and_networks_are_read() {
        let images = parse_docker_images(
            "{\"CreatedAt\":\"2026-12-16\",\"CreatedSince\":\"7 days ago\",\"ID\":\"deacde40308b\",\"Repository\":\"alpine\",\"Size\":\"13.6MB\",\"Tag\":\"3\"}",
        );
        assert_eq!(images[0].id, "deacde40308b");
        assert_eq!(images[0].repository, "alpine");
        assert_eq!(
            (images[0].tag.as_str(), images[0].size.as_str()),
            ("3", "13.6MB")
        );
        assert_eq!(images[0].created, "7 days ago");
        let volumes = parse_docker_volumes(
            "{\"Driver\":\"local\",\"Mountpoint\":\"/var/lib/docker/volumes/db/_data\",\"Name\":\"db\"}",
        );
        assert_eq!(
            (volumes[0].name.as_str(), volumes[0].driver.as_str()),
            ("db", "local")
        );
        let networks = parse_docker_networks(
            "{\"Driver\":\"bridge\",\"ID\":\"7cc0da4c0c4c\",\"Name\":\"bridge\",\"Scope\":\"local\"}",
        );
        assert_eq!(networks[0].id, "7cc0da4c0c4c");
        assert_eq!(
            (networks[0].name.as_str(), networks[0].scope.as_str()),
            ("bridge", "local")
        );
    }
}

/// Сквозные тесты на настоящем sshd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::container_failure::{ContainerFailure, ContainerReason};
    use crate::container_runtime::live_tests::FakeDocker;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::ssh::live_tests::{docker_server, fw_server};
    use crate::sudo::live_tests::{LiveAccount, PASSWORD};

    /// Контейнер создаётся один раз с нужными правами, даже если программа в
    /// нём написала «Permission denied».
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_container_is_created_only_once() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        let input: DockerCreateInput = serde_json::from_value(serde_json::json!({
            "image": "app", "command": "write", "detached": false,
            "ports": [], "environment": [], "volumes": [], "networks": [],
        }))
        .unwrap();
        for (mode, user, runs_as) in [
            ("open", "fwadmin", "fwadmin"),
            ("closed", "fwadmin", "root"),
            ("closed", "fwpass", "root"),
        ] {
            docker.mode(mode);
            let mut live = LiveAccount::connect(user, PASSWORD);
            let error =
                create_container(&mut live.client, &live.profile, &live.store, &input).unwrap_err();
            assert_eq!(error, "sh: /data: Permission denied", "{mode} {user}");
            assert_eq!(
                docker.calls(" run "),
                [format!("{runs_as} run app sh -lc write")]
            );
        }

        // Служба не отвечает: действие не запускается.
        docker.mode("stopped");
        let mut live = LiveAccount::connect("fwadmin", PASSWORD);
        let error =
            create_container(&mut live.client, &live.profile, &live.store, &input).unwrap_err();
        assert!(error.contains("failed to connect"), "{error}");
        assert!(docker.calls(" run ").is_empty());
    }

    /// Контейнеры приходят страницей вместе с нагрузкой, найденной по
    /// идентификатору, а описание — как его печатает программа.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_containers_are_listed_with_their_load() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        docker.mode("open");
        sh(
            &mut docker.root,
            r#"cd /tmp/fake-docker
for i in 1 2 3; do echo "{\"ID\":\"id$i\",\"Names\":\"web$i\",\"State\":\"running\"}"; done > ps
echo '{"ID":"id2","Name":"web2","CPUPerc":"2.5%"}' > stats"#,
        );
        let (live, id) = fw_server();
        let page = docker_snapshot(&live.store, &id, "containers", 0, 2, None).unwrap();
        let load = page
            .containers
            .iter()
            .map(|item| (item.name.as_str(), item.cpu_percent))
            .collect::<Vec<_>>();
        assert_eq!(load, [("web1", None), ("web2", Some(2.5))]);
        assert_eq!((page.runtime.as_str(), page.has_more), ("docker", true));
        assert_eq!(
            docker.calls(" stats "),
            ["root stats --no-stream --format {{json .}} id1 id2"]
        );
        let page = docker_snapshot(&live.store, &id, "containers", 2, 2, None).unwrap();
        assert_eq!((page.containers.len(), page.has_more), (1, false));
        let page = docker_snapshot(&live.store, &id, "volumes", 0, 2, None).unwrap();
        assert!(page.volumes.is_empty());
        assert!(docker_snapshot(&live.store, &id, "pods", 0, 2, None).is_err());
        let text = docker_inspect(&live.store, &id, "web1", "container", None).unwrap();
        assert_eq!(text.trim(), "true");
        docker_action(&live.store, &id, "volume-rm", "my data", None).unwrap();
        assert_eq!(docker.calls(" volume rm "), ["root volume rm my data"]);
    }

    /// Выполняет команду на сервере с Docker и возвращает её вывод.
    fn on(live: &crate::ssh::live_tests::Live, id: &str, command: &str) -> String {
        with_client(&live.store, id, None, |client, _| client.exec_ok(command))
            .unwrap()
            .trim()
            .to_string()
    }

    /// Причина отказа.
    fn refused<T: std::fmt::Debug>(result: Result<T, String>) -> ContainerFailure {
        let error = result.unwrap_err();
        ContainerFailure::parse(&error).unwrap_or_else(|| panic!("{error}"))
    }

    /// Состояния, порядок действий и их итоги на настоящем Docker.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_docker_actions_tell_how_they_ended() {
        let Some((live, id, _turn)) = docker_server() else {
            return;
        };
        let act = |name: &str, action| {
            actions::run_container_action(&live.store, &id, name, action, None)
        };
        on(&live, &id, "docker run -d --name loop --restart always alpine:3 sh -c 'exit 3'; docker run -d --name slow --stop-timeout 40 alpine:3 sh -c 'trap : TERM; while :; do sleep 1; done'; docker create --name brief alpine:3 sh -c 'exit 7'; docker run -d --name sick --health-cmd 'exit 1' --health-interval 1s --health-retries 1 --label com.docker.compose.project=shop alpine:3 sleep 600; sleep 4");
        let list = lists::list_containers(&live.store, &id, None).unwrap();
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
        let stopped = act("loop", ContainerAction::Stop).unwrap().unwrap();
        assert_eq!(stopped.state, ContainerState::Exited);
        let brief = act("brief", ContainerAction::Start).unwrap().unwrap();
        assert_eq!(
            (brief.state, brief.exit_code),
            (ContainerState::Exited, Some(7))
        );
        let sick = find("sick").id.clone();
        let paused = act(&sick, ContainerAction::Pause).unwrap().unwrap();
        assert_eq!(paused.state, ContainerState::Paused);
        let resumed = act(&sick, ContainerAction::Unpause).unwrap().unwrap();
        assert_eq!(resumed.state, ContainerState::Running);

        // Работающий не удаляется, остановленный исчезает, второго раза нет.
        let busy = refused(act("sick", ContainerAction::Remove));
        assert_eq!(busy.reason, ContainerReason::InUse);
        assert_eq!(busy.container.unwrap().state, ContainerState::Running);
        assert_eq!(act("brief", ContainerAction::Remove), Ok(None));
        let gone = refused(act("brief", ContainerAction::Start));
        assert_eq!(gone.reason, ContainerReason::NotFound);

        // Остановка молчит 40 секунд, дольше обычного срока команды, а чтения
        // экранов тем временем идут.
        std::thread::scope(|scope| {
            let stop = scope.spawn(|| act("slow", ContainerAction::Stop));
            std::thread::sleep(std::time::Duration::from_secs(2));
            let started = std::time::Instant::now();
            lists::list_containers(&live.store, &id, None).unwrap();
            assert!(started.elapsed().as_secs() < 10);
            assert!(!stop.is_finished());
            let slow = stop.join().unwrap().unwrap().unwrap();
            assert_eq!(slow.state, ContainerState::Exited);
        });
    }

    /// Создание: точка входа получает команду как есть, образ без запуска
    /// оставляет контейнер, занятое имя названо, секретов в сведениях нет, а
    /// строки stderr в журнале есть.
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
        let draft = |change: &dyn Fn(&mut ContainerDraft)| {
            let mut draft = ContainerDraft {
                image: "alpine:3".to_string(),
                ..ContainerDraft::default()
            };
            change(&mut draft);
            create::create_container(&live.store, &id, &draft, None)
        };
        let echo = draft(&|it| {
            it.image = "app:1".to_string();
            it.name = "echo".to_string();
            it.command = "--port '80 81'".to_string();
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            (echo.state, echo.exit_code),
            (ContainerState::Exited, Some(0))
        );
        let read = |name: &str| profile::read_container(&live.store, &id, name, None);
        assert_eq!(read("echo").unwrap().journal.unwrap(), ["app --port 80 81"]);

        let web = draft(&|it| {
            it.name = "web".to_string();
            it.command = "sh -c 'echo out; echo err >&2; sleep 600'".to_string();
            it.ports = vec!["127.0.0.1:9000:80".to_string()];
            it.environment = vec!["SECRET=hunter2".to_string()];
            it.volumes = vec!["data:/data".to_string()];
            it.restart_policy = RestartPolicy::UnlessStopped;
            it.memory = "64m".to_string();
            it.cpus = "0.5".to_string();
        })
        .unwrap()
        .unwrap();
        assert_eq!(web.state, ContainerState::Running);
        assert_eq!(web.ports, ["127.0.0.1:9000->80/tcp"]);
        assert_eq!(web.restart_policy.as_deref(), Some("unless-stopped"));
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
        let request = serde_json::from_value(serde_json::json!({
            "source": "container", "container": "web", "lines": 10,
        }))
        .unwrap();
        let logs = crate::logs::logs(&live.store, &id, &request, None).unwrap();
        assert!(logs.contains("err"), "{logs}");
        let whole =
            profile::inspect_resource(&live.store, &id, ResourceKind::Container, "web", None)
                .unwrap();
        assert!(whole.contains("hunter2"));
        let load = lists::read_load(&live.store, &id, None).unwrap();
        assert_eq!(load.len(), 1);
        assert!(web.id.starts_with(&load[0].id) && load[0].memory_usage_bytes.is_some());

        let taken = refused(draft(&|it| it.name = "web".to_string()));
        assert_eq!(taken.reason, ContainerReason::NameTaken);
        // Порт занят: программа создала контейнер, но не запустила.
        let clash = refused(draft(&|it| {
            it.name = "clash".to_string();
            it.ports = vec!["127.0.0.1:9000:80".to_string()];
        }));
        assert_eq!(clash.reason, ContainerReason::Failed);
        assert!(clash.detail.contains("9000"), "{}", clash.detail);
        assert_eq!(clash.container.unwrap().state, ContainerState::Created);
        // Разовая задача удаляет себя сама.
        assert_eq!(
            draft(&|it| {
                it.command = "true".to_string();
                it.remove_on_exit = true;
            }),
            Ok(None)
        );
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
        let remove =
            |kind, name: &str| actions::remove_resource(&live.store, &id, kind, name, None);
        let create =
            |kind, name: &str| actions::create_resource(&live.store, &id, kind, name, None);
        remove(ResourceKind::Image, "two:1").unwrap();
        let images = lists::list_images(&live.store, &id, None).unwrap().items;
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
        let volumes = lists::list_volumes(&live.store, &id, None).unwrap().items;
        assert!(volumes[0].in_use && volumes[0].mountpoint.is_some());
        for kind in [ResourceKind::Volume, ResourceKind::Network] {
            let failure = refused(remove(kind, "shop"));
            assert_eq!(failure.reason, ContainerReason::InUse);
            assert!(!failure.detail.is_empty());
        }
        on(&live, &id, "docker rm -f user");
        let volumes = lists::list_volumes(&live.store, &id, None).unwrap().items;
        assert!(!volumes[0].in_use);
        for kind in [ResourceKind::Volume, ResourceKind::Network] {
            remove(kind, "shop").unwrap();
            assert_eq!(
                refused(remove(kind, "shop")).reason,
                ContainerReason::NotFound
            );
        }
        let networks = lists::list_networks(&live.store, &id, None).unwrap().items;
        assert_eq!(networks.len(), 3);
        assert!(networks.iter().all(|network| network.builtin));
        // Реестра под этим адресом нет: отказ программы с её сообщением.
        let failure = refused(actions::pull_image(
            &live.store,
            &id,
            "127.0.0.1:1/none:1",
            None,
        ));
        assert_eq!(failure.reason, ContainerReason::Failed);
        assert!(!failure.detail.is_empty());
    }

    /// Нет Docker и Podman — отказ с кодом, а не текст.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_server_without_containers_says_so() {
        let _turn = firewall_server_turn();
        let (live, id) = fw_server();
        let failure = refused(lists::list_containers(&live.store, &id, None).map(|_| ()));
        assert_eq!(
            (failure.reason, failure.detail.as_str()),
            (ContainerReason::Unavailable, "")
        );
    }
}
