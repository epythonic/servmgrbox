//! Центр проблем: факты, по которым видно, что с сервером не так.
//!
//! Здесь только чтение: что из прочитанного считать проблемой, решает интерфейс,
//! потому что для этого нужно помнить прошлые чтения. Проверка идёт сама, по
//! расписанию, поэтому от root не выполняется ничего: каждый sudo остаётся в
//! журнале сервера. Чего без root не узнать, то названо непрочитанным.

pub(crate) mod hidden;
#[cfg(test)]
mod live_tests;
pub(crate) mod messages;
mod models;

pub(crate) use self::models::*;
use crate::container_items;
use crate::container_items::{ContainerHealth, ContainerState};
use crate::container_runtime;
use crate::file_systems;
use crate::file_systems::FileSystemKind;
use crate::memory_load::{parse_load_averages, MemoryTable};
use crate::models::ServerProfile;
use crate::package_manager;
use crate::package_upgrades;
use crate::reboot_need;
use crate::script_output::{new_mark, sections};
use crate::server_call::ServerCall;
use crate::ssh::Limits;
use crate::ssh::{detect_capabilities, SshClient};
use crate::AppError;
use std::collections::HashMap;
use std::time::Duration;

/// Скрипт частых признаков; его же проверяют сценарии в `scripts/access/`.
const SIGNALS_SCRIPT: &str = include_str!("scripts/problem_signals.sh");
/// Скрипт редких признаков.
const UPDATES_SCRIPT: &str = include_str!("scripts/problem_updates.sh");
/// Длиннее ключа проблемы не бывает: путь в Linux не длиннее 4096 байт, и буква
/// пути занимает до четырёх.
const MAX_KEY_BYTES: usize = 4 * 4096 + 64;
/// Предел вывода частых признаков.
const SIGNALS_LIMIT: usize = 512 * 1024;
/// Предел вывода редких: по строке на обновление.
const UPDATES_LIMIT: usize = 8 * 1024 * 1024;
/// Сколько ждать ответа, если вывода нет. Проверка занимает соединение экранов,
/// и пользователь не должен ждать её дольше.
const PATIENCE: Duration = Duration::from_secs(10);
/// Менеджер пакетов на слабом сервере думает дольше.
const UPDATES_PATIENCE: Duration = Duration::from_secs(25);
/// Сколько секунд ждать одну сетевую файловую систему.
const DISK_PATIENCE: u8 = 1;

/// Читает одну часть признаков. `unattended` — у приложения никого нет: если для
/// подключения нужен ответ человека, ошибка — `AppError::NEEDS_PERSON`.
pub(crate) fn read(
    call: &ServerCall,
    part: ProblemPart,
    unattended: bool,
) -> Result<ProblemSignals, AppError> {
    let work = |client: &mut SshClient, _: &ServerProfile| match part {
        ProblemPart::System => system(client).map(ProblemSignals::System),
        ProblemPart::Containers => containers(client).map(ProblemSignals::Containers),
        ProblemPart::Updates => updates(client).map(ProblemSignals::Updates),
    };
    if unattended {
        crate::ssh::with_client_unattended(call, work)
    } else {
        crate::ssh::with_client(call, work)
    }
}

/// Память, нагрузка, диски и упавшие службы.
fn system(client: &mut SshClient) -> Result<SystemSignals, AppError> {
    let mark = new_mark();
    let script = format!(
        "mark={mark}\n{SIGNALS_SCRIPT}\n{}\nprintf '%s end\\n' \"$mark\"\n",
        file_systems::script(DISK_PATIENCE, false)
    );
    let output = client.read_script(
        &script,
        &[],
        Limits::of_output(SIGNALS_LIMIT).with_silence(PATIENCE),
    )?;
    parse_system(&output, &mark)
}

/// Разбирает ответ. Оборванный — ошибка: без конца списка дисков нельзя сказать,
/// что с остальными всё в порядке.
fn parse_system(output: &str, mark: &str) -> Result<SystemSignals, AppError> {
    let parts = sections(output, mark);
    if !parts.contains_key("end") {
        return Err("The server returned an incomplete answer".into());
    }
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let first = |name: &str| lines(name).first().copied().unwrap_or_default();
    Ok(SystemSignals {
        memory: MemoryTable::read(lines("memory")).memory(),
        load: parse_load_averages(first("load")).map(|averages| averages[1]),
        cores: first("cores")
            .trim()
            .parse()
            .ok()
            .filter(|cores| *cores > 0),
        uptime_seconds: parse_uptime(first("uptime")),
        disks: file_systems::parse(lines("disks"))
            .into_iter()
            // Файлы в памяти занимают её, а не диск.
            .filter(|system| system.kind != FileSystemKind::Memory || system.mount == "/")
            .collect(),
        services: failed_services(&parts),
    })
}

/// Время работы в целых секундах: первое число `/proc/uptime`.
fn parse_uptime(line: &str) -> Option<u64> {
    let whole = line.split_whitespace().next()?.split('.').next()?;
    whole.parse().ok()
}

/// Службы в сбое. Нет ни одной из двух частей — на сервере нет systemd.
fn failed_services(parts: &HashMap<&str, Vec<&str>>) -> FailedServices {
    if let Some(answer) = parts.get("services-unread") {
        return FailedServices::Unread {
            detail: answer.join("\n").trim().to_string(),
        };
    }
    let Some(lines) = parts.get("services") else {
        return FailedServices::Absent;
    };
    FailedServices::Known {
        // Перед именем бывает знак состояния: старый systemd ставит его и с --plain.
        names: lines
            .iter()
            .filter_map(|line| {
                line.split_whitespace()
                    .take(2)
                    .find(|word| word.ends_with(".service"))
            })
            .map(str::to_string)
            .collect(),
    }
}

/// Контейнеры, с которыми что-то не так. Отказ программы — это ответ «не
/// проверено», а отмена и вопросы о соединении остаются ошибками.
fn containers(client: &mut SshClient) -> Result<ContainerSignals, AppError> {
    let capabilities = detect_capabilities(client)?;
    if !capabilities.docker && !capabilities.podman {
        return Ok(ContainerSignals::Absent);
    }
    let failed = |detail: &str| ContainerSignals::Failed {
        detail: detail.to_string(),
    };
    let runtime = match container_runtime::find(client)? {
        Ok(runtime) if runtime.as_root => return Ok(ContainerSignals::NeedsRoot),
        Ok(runtime) => runtime,
        Err(reasons) => return Ok(failed(&reasons)),
    };
    match container_items::containers_without_root(client, &runtime, PATIENCE) {
        Ok((containers, complete)) => Ok(ContainerSignals::Known {
            troubled: containers
                .into_iter()
                .filter_map(|container| {
                    let trouble = if container.state == ContainerState::Restarting {
                        ContainerTrouble::Restarting
                    } else if container.health == Some(ContainerHealth::Unhealthy)
                        && container.state == ContainerState::Running
                    {
                        ContainerTrouble::Unhealthy
                    } else {
                        return None;
                    };
                    Some(TroubledContainer {
                        name: container.name,
                        trouble,
                    })
                })
                .collect(),
            complete,
        }),
        Err(error) if error.is_decided() => Err(error),
        Err(error) => Ok(failed(&error.to_string())),
    }
}

/// Исправления безопасности и перезагрузка.
fn updates(client: &mut SshClient) -> Result<UpdateSignals, AppError> {
    let mark = new_mark();
    let script = [
        package_manager::COMMON_SCRIPT,
        package_upgrades::SCRIPT,
        reboot_need::SCRIPT,
        UPDATES_SCRIPT,
    ]
    .join("\n");
    let output = client.read_script(
        &script,
        &[&mark],
        Limits::of_output(UPDATES_LIMIT).with_silence(UPDATES_PATIENCE),
    )?;
    parse_updates(&output, &mark)
}

/// Разбирает ответ о пакетах и перезагрузке.
fn parse_updates(output: &str, mark: &str) -> Result<UpdateSignals, AppError> {
    let parts = sections(output, mark);
    if !parts.contains_key("end") {
        return Err("The server returned an incomplete answer".into());
    }
    let first = |name: &str| {
        parts
            .get(name)
            .and_then(|lines| lines.first())
            .map(|line| line.trim())
            .unwrap_or_default()
    };
    let manager = package_manager::supported(first("manager"));
    Ok(UpdateSignals {
        manager,
        manager_name: first("manager").to_string(),
        updates: manager.map(|manager| package_upgrades::security_updates(&parts, manager)),
        reboot: reboot_need::judge(&parts),
        now: first("now").parse().ok(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package_upgrades::SecurityAnswer;
    use crate::reboot_need::RebootNeed;

    /// Ответ Debian: одна упавшая служба, полный по inode диск и tmpfs.
    const DEBIAN: &str = "M memory\nMemTotal: 1000 kB\nMemAvailable: 40 kB\nM load\n0.10 9.00 3.00 1/200 5\nM uptime\n28639.56 91150.70\nM cores\n4\nM services\nzz-failed.service loaded failed failed Test service\n● old.service not-found failed failed old.service\n\nM disks\nmount\t8:1\text4\t/dev/sda1\t/\t/\t\nspace\t8:1\t1000\t400\t600\ninodes\t8:1\t100\t97\nmount\t0:5\ttmpfs\ttmpfs\t/\t/run\t\nspace\t0:5\t10\t10\t0\nM end\n";

    /// Факты прочитаны, а файлы в памяти диском не названы.
    #[test]
    fn signals_of_a_server_are_read() {
        let signals = parse_system(DEBIAN, "M").unwrap();
        assert_eq!(signals.memory.unwrap().percent, 96.0);
        assert_eq!((signals.load, signals.cores), (Some(9.0), Some(4)));
        assert_eq!(signals.uptime_seconds, Some(28_639));
        assert_eq!(signals.disks.len(), 1);
        assert_eq!(signals.disks[0].inodes.as_ref().unwrap().percent, 97.0);
        assert_eq!(
            signals.services,
            FailedServices::Known {
                names: vec!["zz-failed.service".to_string(), "old.service".to_string()]
            }
        );
    }

    /// Чего нет в ответе, то неизвестно, а не в порядке: нет systemd и systemd не
    /// ответил — разные ответы, оборванный вывод — ошибка.
    #[test]
    fn what_was_not_told_is_not_called_fine() {
        let silent = parse_system("M memory\nM load\nM cores\nM disks\nM end\n", "M").unwrap();
        assert!(silent.memory.is_none() && silent.load.is_none() && silent.cores.is_none());
        assert_eq!(silent.uptime_seconds, None);
        assert_eq!(parse_uptime("soon 5"), None);
        assert_eq!(silent.services, FailedServices::Absent);
        let broken = parse_system(
            "M services-unread\nFailed to connect to bus\nM disks\nM end\n",
            "M",
        )
        .unwrap();
        assert_eq!(
            broken.services,
            FailedServices::Unread {
                detail: "Failed to connect to bus".to_string()
            }
        );
        assert!(parse_system(&DEBIAN.replace("M end\n", ""), "M").is_err());
    }

    /// Исправления и перезагрузка читаются теми же правилами, что в разделах.
    #[test]
    fn updates_are_read_like_in_their_sections() {
        let quiet = "M manager\napt\nM upgrades\nListing...\nM lists\nmissing\nM sources\n5\nM now\n9\nM kernel-running\n6.1.0-1-amd64\nM reboot-flag\nlibc6\nM end\n";
        let signals = parse_updates(quiet, "M").unwrap();
        assert_eq!(signals.updates.unwrap().answer, SecurityAnswer::NoLists);
        assert!(matches!(signals.reboot, RebootNeed::Needed { .. }));
        assert_eq!(signals.now, Some(9));
        let other = parse_updates("M manager\ndnf\nM kernel-running\n5.14\nM end\n", "M").unwrap();
        assert!(other.updates.is_none() && other.manager_name == "dnf");
        assert!(parse_updates("M manager\napt\n", "M").is_err());
    }
}
