use crate::container_runtime::find_shell;
use crate::models::*;
use crate::providers::docker_since_shell_argument;
use crate::ssh::{
    bounded_output, command_error, is_permission_error, quote_shell, with_client, ExecOutput,
    SshClient, COMMAND_TIMEOUT, LONG_COMMAND_TIMEOUT, MAX_LOG_OUTPUT_BYTES,
};
use crate::storage::Store;
use crate::sudo::{execute_privileged_long, run_as};
use serde_json::Value;
use std::time::Duration;

const SECURITY_SCRIPT: &str = r#"
updates=0
security=0
container_update=0
package_supported=0
last=
lines=

if command -v apt-get >/dev/null 2>&1; then
  package_supported=1
  lines=$(LC_ALL=C apt list --upgradable 2>/dev/null | sed '1d')
  updates=$(printf '%s\n' "$lines" | awk 'NF {n++} END {print n+0}')
  security=$(printf '%s\n' "$lines" | grep -Eic 'security|ubuntu.*-security' || true)
  last=$(stat -c %y /var/lib/apt/periodic/update-success-stamp 2>/dev/null || stat -c %y /var/lib/apt/lists 2>/dev/null || true)
elif command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then
  package_supported=1
  if command -v dnf >/dev/null 2>&1; then manager=dnf; else manager=yum; fi
  lines=$(LC_ALL=C "$manager" -q check-update 2>/dev/null || true)
  updates=$(printf '%s\n' "$lines" | awk 'NF >= 3 && $1 !~ /^Last/ {n++} END {print n+0}')
  security=$(LC_ALL=C "$manager" -q updateinfo list security updates 2>/dev/null | awk 'NF >= 3 {n++} END {print n+0}')
  last=$(stat -c %y "/var/cache/$manager" 2>/dev/null || true)
elif command -v zypper >/dev/null 2>&1; then
  package_supported=1
  lines=$(LC_ALL=C zypper --non-interactive list-updates 2>/dev/null || true)
  updates=$(printf '%s\n' "$lines" | awk -F '|' '$1 ~ /^[[:space:]]*v[[:space:]]*$/ {n++} END {print n+0}')
  security=$(LC_ALL=C zypper --non-interactive list-patches --category security 2>/dev/null | awk -F '|' '$1 ~ /^[[:space:]]*needed[[:space:]]*$/ {n++} END {print n+0}')
  last=$(stat -c %y /var/cache/zypp 2>/dev/null || true)
elif command -v pacman >/dev/null 2>&1; then
  package_supported=1
  lines=$(LC_ALL=C pacman -Qu 2>/dev/null || true)
  updates=$(printf '%s\n' "$lines" | awk 'NF {n++} END {print n+0}')
  last=$(stat -c %y /var/lib/pacman/sync 2>/dev/null || true)
elif command -v apk >/dev/null 2>&1; then
  package_supported=1
  lines=$(LC_ALL=C apk version -l '<' 2>/dev/null || true)
  updates=$(printf '%s\n' "$lines" | awk 'NF {n++} END {print n+0}')
  if apk audit --help >/dev/null 2>&1; then security=$(LC_ALL=C apk audit 2>/dev/null | awk 'NF {n++} END {print n+0}'); fi
  last=$(stat -c %y /var/cache/apk 2>/dev/null || true)
fi

printf '%s\n' "$lines" | grep -Eiq '^(docker|containerd|podman)' && container_update=1
reboot=0
if [ -e /var/run/reboot-required ]; then reboot=1
elif command -v needs-restarting >/dev/null 2>&1; then needs-restarting -r >/dev/null 2>&1 || reboot=1
fi
printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$updates" "$security" "$reboot" "$(uname -r 2>/dev/null || printf unknown)" "$last" "$container_update" "$package_supported"
(docker --version 2>/dev/null || podman --version 2>/dev/null || true)
"#;

pub fn compose_projects(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<Vec<ComposeProject>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        // У скрипта свой общий срок в 120 секунд и ограничения на каждый
        // проект, поэтому таймаут простоя должен быть заметно больше: иначе
        // пауза в выводе оборвёт обход раньше, чем он закончится.
        let output = client.exec_posix_script_bounded_with_timeout(
            COMPOSE_SCAN_SCRIPT,
            &[],
            COMPOSE_SCAN_OUTPUT_LIMIT,
            COMPOSE_SCAN_IDLE_TIMEOUT,
        )?;
        Ok(parse_compose_scan(&output))
    })
}

/// Действие над проектом Compose.
pub struct ComposeRequest<'a> {
    /// Файл проекта на сервере.
    pub path: &'a str,
    pub action: &'a str,
    pub service: Option<&'a str>,
    /// Команда для `exec` или `служба=число` для `scale`.
    pub command: Option<&'a str>,
    /// Сколько строк журнала показать.
    pub lines: Option<u32>,
    /// С какого времени показать журнал.
    pub since: Option<&'a str>,
}

/// Выполняет действие Compose и возвращает его вывод.
pub fn compose_action(
    store: &Store,
    server_id: &str,
    request: &ComposeRequest<'_>,
    operation_id: Option<&str>,
) -> Result<String, String> {
    if request.path.trim().is_empty() || request.path.contains('\n') {
        return Err("Choose a valid Compose file".to_string());
    }
    if let Some(service) = request.service {
        validate_simple_name(service, "service")?;
    }
    with_client(store, server_id, operation_id, |client, profile| {
        if request.action == "logs" {
            compose_logs(client, profile, store, request)
        } else {
            change_compose(client, profile, store, request)
        }
    })
}

/// Читает журнал проекта: сначала от пользователя соединения, при отказе — от
/// root. Повтор допустим, потому что команда только читает.
fn compose_logs(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &ComposeRequest<'_>,
) -> Result<String, String> {
    let mut args = format!(
        "logs --tail {}",
        request.lines.unwrap_or(300).clamp(1, 5000)
    );
    if let Some(since) = docker_since_shell_argument(request.since)? {
        args.push_str(&format!(" --since {since}"));
    }
    args.push_str(&format!(
        " {}",
        request.service.map(quote_shell).unwrap_or_default()
    ));
    let command = compose_command(request.path, &args);
    let mut read = |as_root| {
        run_as(
            client,
            profile,
            store,
            as_root,
            &command,
            Some(MAX_LOG_OUTPUT_BYTES),
            COMMAND_TIMEOUT,
        )
    };
    let mut output = read(false)?;
    if output.exit_code != 0 && is_permission_error(&output) {
        output = read(true)?;
    }
    if output.exit_code == 0 {
        Ok(bounded_output(output.stdout))
    } else {
        Err(command_error(&output))
    }
}

/// Выясняет, нужен ли root, чтобы работать с проектом: читает его файлы
/// (`config`) и обращается к службе (`ps`), ничего не меняя.
///
/// Compose может работать через другую программу, чем раздел Docker, и сам
/// читает `env_file` и включённые файлы, поэтому спрашивается именно он. Если
/// проба не удалась не из-за прав, действие запускать нельзя.
fn compose_needs_root(client: &mut SshClient, path: &str) -> Result<bool, String> {
    let probe = format!(
        "if [ ! -r {} ]; then echo 'Permission denied' >&2; exit 1; fi; {{ {}; }} && {}",
        quote_shell(path),
        compose_command(path, "config >/dev/null"),
        compose_command(path, "ps >/dev/null")
    );
    let output = client.exec_bounded(&probe, 64 * 1024)?;
    if output.exit_code == 0 {
        Ok(false)
    } else if is_permission_error(&output) {
        Ok(true)
    } else {
        Err(command_error(&output))
    }
}

/// Выполняет изменяющее действие Compose. Права выясняются заранее, а само
/// действие запускается не больше одного раза.
fn change_compose(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &ComposeRequest<'_>,
) -> Result<String, String> {
    let service = request.service.map(quote_shell);
    let command = request.command.filter(|value| !value.trim().is_empty());
    let simple = match request.action {
        "up" => Some("up -d".to_string()),
        "down" => Some("down".to_string()),
        "restart" => Some(format!("restart {}", service.clone().unwrap_or_default())),
        "pull" => Some("pull".to_string()),
        "rebuild" => Some("up -d --build".to_string()),
        "scale" => Some(format!(
            "up -d --scale {}",
            quote_shell(
                command
                    .filter(|value| value.contains('='))
                    .ok_or_else(|| "Enter scale as service=count".to_string())?
            )
        )),
        "exec" => None,
        _ => return Err("Unsupported Compose action".to_string()),
    };
    let as_root = compose_needs_root(client, request.path)?;
    let mut run = |args: &str, idle| -> Result<ExecOutput, String> {
        run_as(
            client,
            profile,
            store,
            as_root,
            &compose_command(request.path, args),
            None,
            idle,
        )
    };
    let args = match simple {
        Some(args) => args,
        None => {
            let service = service.ok_or_else(|| "Choose a Compose service".to_string())?;
            let command = command.ok_or_else(|| "Enter a command".to_string())?;
            let running = run(&format!("ps -q {service}"), COMMAND_TIMEOUT)?;
            if running.exit_code != 0 {
                return Err(command_error(&running));
            }
            if running.stdout.trim().is_empty() {
                return Err(format!(
                    "Start {} before running a command.",
                    request.service.unwrap_or_default()
                ));
            }
            let shell = find_shell(|shell| {
                run(
                    &format!("exec -T {service} {} -c exit", quote_shell(shell)),
                    COMMAND_TIMEOUT,
                )
            })?;
            format!(
                "exec -T {service} {} -c {}",
                quote_shell(shell),
                quote_shell(command)
            )
        }
    };
    // Пересборка, загрузка образов и up/down могут молчать минутами.
    let output = run(&args, LONG_COMMAND_TIMEOUT)?;
    if output.exit_code == 0 {
        Ok(format!("{}{}", output.stdout, output.stderr))
    } else {
        Err(command_error(&output))
    }
}

pub fn security(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<SecuritySnapshot, String> {
    with_client(store, server_id, operation_id, |client, _| {
        // Проверка обновлений (`dnf check-update`, `apt list --upgradable`)
        // может долго ничего не выводить, поэтому таймаут простоя увеличен.
        let output = client.exec_bounded_with_timeout(
            SECURITY_SCRIPT,
            MAX_LOG_OUTPUT_BYTES,
            LONG_COMMAND_TIMEOUT,
        )?;
        if output.exit_code != 0 {
            return Err(command_error(&output));
        }
        let mut lines = output.stdout.lines();
        let fields = lines
            .next()
            .unwrap_or_default()
            .split('\t')
            .collect::<Vec<_>>();
        Ok(SecuritySnapshot {
            updates: fields.first().and_then(|v| v.parse().ok()).unwrap_or(0),
            security_updates: fields.get(1).and_then(|v| v.parse().ok()).unwrap_or(0),
            reboot_required: fields.get(2) == Some(&"1"),
            kernel_version: fields.get(3).unwrap_or(&"unknown").to_string(),
            last_package_update: fields
                .get(4)
                .filter(|v| !v.trim().is_empty())
                .map(|v| v.to_string()),
            container_version: lines
                .next()
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            container_update_available: fields.get(5) == Some(&"1"),
            package_updates_available: fields.get(6) == Some(&"1"),
        })
    })
}

pub fn quick_action(
    store: &Store,
    server_id: &str,
    action: &str,
    operation_id: Option<&str>,
) -> Result<String, String> {
    let command = match action {
        "reboot" => "if command -v shutdown >/dev/null 2>&1; then shutdown -r +1 'Scheduled by servmgrbox'; elif command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then systemctl reboot; elif command -v reboot >/dev/null 2>&1; then reboot; else echo 'No supported reboot command is installed' >&2; exit 69; fi",
        "shutdown" => "if command -v shutdown >/dev/null 2>&1; then shutdown -h +1 'Scheduled by servmgrbox'; elif command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then systemctl poweroff; elif command -v poweroff >/dev/null 2>&1; then poweroff; else echo 'No supported shutdown command is installed' >&2; exit 69; fi",
        "clear-cache" => "sync; echo 3 > /proc/sys/vm/drop_caches",
        "restart-ssh" => "if ! { command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; } && ! command -v rc-service >/dev/null 2>&1 && ! command -v service >/dev/null 2>&1; then echo 'No supported service manager is available to restart SSH' >&2; exit 69; fi; nohup sh -c 'sleep 1; if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then systemctl restart ssh.service 2>/dev/null || systemctl restart sshd.service; elif command -v rc-service >/dev/null 2>&1; then rc-service sshd restart 2>/dev/null || rc-service ssh restart; else service ssh restart 2>/dev/null || service sshd restart; fi' >/dev/null 2>&1 &",
        "restart-docker" => "if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then systemctl restart docker.service 2>/dev/null || systemctl restart podman.service; elif command -v rc-service >/dev/null 2>&1; then rc-service docker restart 2>/dev/null || rc-service podman restart; elif command -v service >/dev/null 2>&1; then service docker restart 2>/dev/null || service podman restart; else echo 'No supported service manager is available to restart the container runtime' >&2; exit 69; fi",
        "update-index" => "if command -v apt-get >/dev/null 2>&1; then apt-get update; elif command -v dnf >/dev/null 2>&1; then dnf makecache; elif command -v yum >/dev/null 2>&1; then yum makecache; elif command -v zypper >/dev/null 2>&1; then zypper --non-interactive refresh; elif command -v pacman >/dev/null 2>&1; then pacman -Sy --noconfirm; elif command -v apk >/dev/null 2>&1; then apk update; else echo 'No supported package manager is installed (APT, DNF, YUM, Zypper, Pacman, or APK)' >&2; exit 69; fi",
        "install-tools" => "if command -v apt-get >/dev/null 2>&1; then DEBIAN_FRONTEND=noninteractive apt-get install -y curl git htop jq; elif command -v dnf >/dev/null 2>&1; then dnf install -y curl git htop jq; elif command -v yum >/dev/null 2>&1; then yum install -y curl git htop jq; elif command -v zypper >/dev/null 2>&1; then zypper --non-interactive install curl git htop jq; elif command -v pacman >/dev/null 2>&1; then pacman -S --needed --noconfirm curl git htop jq; elif command -v apk >/dev/null 2>&1; then apk add curl git htop jq; else echo 'No supported package manager is installed (APT, DNF, YUM, Zypper, Pacman, or APK)' >&2; exit 69; fi",
        _ => return Err("Unsupported server action".to_string()),
    };
    with_client(store, server_id, operation_id, |client, profile| {
        execute_privileged_long(client, profile, store, command)
    })
}

pub fn run_command(
    store: &Store,
    server_id: &str,
    command: &str,
    operation_id: Option<&str>,
) -> Result<CommandResult, String> {
    if command.trim().is_empty() || command.len() > 20_000 {
        return Err("Enter a command no larger than 20 KB".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        let output = client.exec(command)?;
        Ok(CommandResult {
            server_id: server_id.to_string(),
            server_name: profile.name.clone(),
            stdout: bounded_output(output.stdout),
            stderr: bounded_output(output.stderr),
            exit_code: output.exit_code,
            error: None,
        })
    })
}

fn validate_simple_name(value: &str, label: &str) -> Result<(), String> {
    if value.is_empty()
        || !value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_.-".contains(ch))
    {
        Err(format!("Invalid {label} name"))
    } else {
        Ok(())
    }
}

const COMPOSE_MODE_MARKER: &str = "__SERVMGRBOX_COMPOSE_MODE__";
const COMPOSE_PROJECT_MARKER: &str = "__SERVMGRBOX_COMPOSE_PROJECT__";
const COMPOSE_SERVICES_MARKER: &str = "__SERVMGRBOX_COMPOSE_SERVICES__";
const COMPOSE_CONFIG_MARKER: &str = "__SERVMGRBOX_COMPOSE_CONFIG__";
const COMPOSE_RUNNING_MARKER: &str = "__SERVMGRBOX_COMPOSE_RUNNING__";
const COMPOSE_SCAN_OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
/// Таймаут простоя для обхода проектов Compose. Общий срок самого скрипта —
/// 120 секунд, и это значение должно быть больше, чтобы зависший обход
/// завершал срок скрипта, а не таймер простоя SSH.
const COMPOSE_SCAN_IDLE_TIMEOUT: Duration = Duration::from_secs(150);

// Один самодостаточный скрипт POSIX sh за одно обращение по SSH собирает
// у каждого проекта Compose службы, итоговую конфигурацию и запущенные
// контейнеры. Разделы обрамлены уникальными маркерами, по которым Rust делит
// вывод; `timeout` на каждую команду и общий срок не дают одному сломанному
// проекту остановить весь обход.
const COMPOSE_SCAN_SCRIPT: &str = r#"runner=''; mode='none'
if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then runner='docker compose'; mode='services'; elif command -v docker-compose >/dev/null 2>&1; then runner='docker-compose'; mode='services'; elif command -v podman-compose >/dev/null 2>&1; then runner='podman-compose'; mode='states'; fi
printf '__SERVMGRBOX_COMPOSE_MODE__\t%s\n' "$mode"
[ -n "$runner" ] || exit 0
guard=''
command -v timeout >/dev/null 2>&1 && guard='timeout 15'
deadline=$(( $(date +%s 2>/dev/null || echo 0) + 120 ))
for root in "$HOME" /opt /srv /var/www; do [ -d "$root" ] && find "$root" -maxdepth 5 -type f \( -iname 'compose.yml' -o -iname 'compose.yaml' -o -iname 'docker-compose.yml' -o -iname 'docker-compose.yaml' -o -iname '*compose*.yml' -o -iname '*compose*.yaml' \) ! -iname '*override*.yml' ! -iname '*override*.yaml' 2>/dev/null; done | awk '!seen[$0]++' | head -100 | while IFS= read -r path; do
  now=$(date +%s 2>/dev/null || echo 0)
  [ "$now" -ge "$deadline" ] && break
  printf '\n__SERVMGRBOX_COMPOSE_PROJECT__\t%s\n' "$path"
  printf '\n__SERVMGRBOX_COMPOSE_SERVICES__\n'
  $guard $runner -f "$path" config --services 2>/dev/null || true
  printf '\n__SERVMGRBOX_COMPOSE_CONFIG__\n'
  $guard $runner -f "$path" config --format json 2>/dev/null || $guard $runner -f "$path" config 2>/dev/null || true
  printf '\n__SERVMGRBOX_COMPOSE_RUNNING__\n'
  if [ "$mode" = 'states' ]; then $guard $runner -f "$path" ps --format '{{.State}}' 2>/dev/null || true; else $guard $runner -f "$path" ps --services 2>/dev/null || true; fi
done
exit 0"#;

pub(crate) fn compose_command(path: &str, args: &str) -> String {
    let path = quote_shell(path);
    format!(
        "if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then docker compose -f {path} {args}; elif command -v docker-compose >/dev/null 2>&1; then docker-compose -f {path} {args}; elif command -v podman-compose >/dev/null 2>&1; then podman-compose -f {path} {args}; else echo 'Docker Compose is unavailable' >&2; exit 127; fi"
    )
}

fn marker_value<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    line.strip_prefix(marker)?.strip_prefix('\t')
}

#[derive(Clone, Copy, PartialEq)]
enum ComposeScanSection {
    Services,
    Config,
    Running,
}

fn parse_compose_scan(text: &str) -> Vec<ComposeProject> {
    let mut lines = text.lines();
    let mode = lines
        .next()
        .and_then(|line| marker_value(line, COMPOSE_MODE_MARKER))
        .map(str::trim);
    let services_mode = mode == Some("services");
    let states_mode = mode == Some("states");
    if !services_mode && !states_mode {
        return Vec::new();
    }
    // Каждая запись: (путь, [службы, конфигурация, запущенные]).
    let mut records: Vec<(String, [String; 3])> = Vec::new();
    let mut section: Option<ComposeScanSection> = None;
    for line in lines {
        if let Some(path) = marker_value(line, COMPOSE_PROJECT_MARKER) {
            records.push((path.to_string(), Default::default()));
            section = None;
        } else if line == COMPOSE_SERVICES_MARKER && !records.is_empty() {
            section = Some(ComposeScanSection::Services);
        } else if line == COMPOSE_CONFIG_MARKER && !records.is_empty() {
            section = Some(ComposeScanSection::Config);
        } else if line == COMPOSE_RUNNING_MARKER && !records.is_empty() {
            section = Some(ComposeScanSection::Running);
        } else if let Some((_, sections)) = records.last_mut() {
            let target = match section {
                Some(ComposeScanSection::Services) => &mut sections[0],
                Some(ComposeScanSection::Config) => &mut sections[1],
                Some(ComposeScanSection::Running) => &mut sections[2],
                None => continue,
            };
            target.push_str(line);
            target.push('\n');
        }
    }
    let mut projects = Vec::new();
    for (path, sections) in records {
        let [services_text, config, running_text] = sections;
        let services = services_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        if services.is_empty() {
            continue;
        }
        let (topology, environment) = compose_metadata(&config);
        let running = if services_mode {
            running_text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .count()
        } else {
            running_text
                .lines()
                .map(str::trim)
                .filter(|line| line.eq_ignore_ascii_case("running"))
                .count()
        };
        let name = std::path::Path::new(&path)
            .parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("compose")
            .to_string();
        projects.push(ComposeProject {
            name,
            path,
            services,
            running,
            topology,
            environment,
        });
    }
    projects
}

fn compose_metadata(text: &str) -> (Vec<String>, Vec<String>) {
    let value =
        serde_json::from_str::<Value>(text).or_else(|_| serde_yaml::from_str::<Value>(text));
    let Ok(value) = value else {
        return (vec![], vec![]);
    };
    let Some(services) = value.get("services").and_then(|value| value.as_object()) else {
        return (vec![], vec![]);
    };
    let mut topology = Vec::new();
    let mut environment = Vec::new();
    for (name, service) in services {
        if let Some(dependencies) = service.get("depends_on") {
            if let Some(items) = dependencies.as_object() {
                topology.extend(
                    items
                        .keys()
                        .map(|dependency| format!("{name} → {dependency}")),
                );
            }
            if let Some(items) = dependencies.as_array() {
                topology.extend(
                    items
                        .iter()
                        .filter_map(|dependency| dependency.as_str())
                        .map(|dependency| format!("{name} → {dependency}")),
                );
            }
        }
        if let Some(values) = service.get("environment") {
            if let Some(items) = values.as_object() {
                environment.extend(items.keys().map(|key| format!("{name}: {key}")));
            }
            if let Some(items) = values.as_array() {
                environment.extend(
                    items
                        .iter()
                        .filter_map(|entry| entry.as_str())
                        .map(|entry| {
                            format!("{name}: {}", entry.split('=').next().unwrap_or(entry))
                        }),
                );
            }
        }
    }
    topology.sort();
    topology.dedup();
    environment.sort();
    environment.dedup();
    (topology, environment)
}

/// Сквозные тесты Compose на `sbx-alpine-fw` с подставным Docker; серверы и
/// запуск описаны в `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::container_runtime::live_tests::FakeDocker;
    use crate::remote_write::live_tests::{firewall_server_turn, sh};
    use crate::sudo::live_tests::{LiveAccount, PASSWORD};

    const FILE: &str = "/tmp/fake-docker/compose.yml";

    /// Команда службе выполняется один раз и с нужными правами: их требует
    /// закрытая служба или закрытый файл проекта.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_compose_action_runs_only_once() {
        let _turn = firewall_server_turn();
        let mut docker = FakeDocker::install();
        let request = |action, command| ComposeRequest {
            path: FILE,
            action,
            service: Some("web"),
            command,
            lines: None,
            since: None,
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
            for (action, command, call) in [
                ("exec", Some("write"), "exec -T web /bin/sh -c write"),
                ("up", None, "up -d"),
            ] {
                let error = change_compose(
                    &mut live.client,
                    &live.profile,
                    &live.store,
                    &request(action, command),
                )
                .unwrap_err();
                assert_eq!(error, "sh: /data: Permission denied", "{mode} {user}");
                assert_eq!(
                    docker.calls(call),
                    [format!("{runs_as} compose -f {FILE} {call}")]
                );
            }
        }

        // Служба не отвечает: действие не запускается.
        docker.mode("stopped");
        sh(&mut docker.root, &format!("chmod 644 {FILE}"));
        let mut live = LiveAccount::connect("fwadmin", PASSWORD);
        let error = change_compose(
            &mut live.client,
            &live.profile,
            &live.store,
            &request("up", None),
        )
        .unwrap_err();
        assert!(error.contains("failed to connect"), "{error}");
        assert!(docker.calls(" up ").is_empty());
    }
}
