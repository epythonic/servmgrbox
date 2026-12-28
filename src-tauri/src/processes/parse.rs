//! Разбор ответов `scripts/process_list.sh` и `scripts/process_details.sh`.
//! Только текст, без обращения к серверу.

use crate::process_group::{container_of, unit_of};
use crate::processes::{ProcessContainer, ProcessDetails, ProcessInfo, ProcessList, ProcessState};
use crate::script_output::sections;
use std::collections::{HashMap, HashSet};

/// Признак потока ядра среди флагов процесса (`PF_KTHREAD`).
const KERNEL_THREAD: u64 = 0x0020_0000;
/// Тиков в секунде, если сервер их не назвал: столько у Linux почти везде.
const USUAL_TICKS: u32 = 100;
/// Сколько знаков имени хранит ядро; более длинное оно обрезает.
const KERNEL_NAME: usize = 15;

/// Состояние по букве ядра. Она относится к главному потоку: пока работают
/// остальные, процесс жив, хотя ядро и пишет Z.
fn state(letter: &str, threads: u32) -> ProcessState {
    match letter {
        "Z" if threads > 1 => ProcessState::Headless,
        "R" => ProcessState::Running,
        "S" => ProcessState::Sleeping,
        "D" => ProcessState::Waiting,
        "T" | "t" => ProcessState::Stopped,
        "Z" | "X" => ProcessState::Zombie,
        "I" => ProcessState::Idle,
        _ => ProcessState::Other,
    }
}

/// Счётчики одного процесса.
struct Counters<'a> {
    state: &'a str,
    parent: u32,
    flags: u64,
    cpu_ticks: u64,
    threads: u32,
    started_ticks: u64,
}

/// Время работы сервера и счётчики по номерам процессов.
fn counters<'a>(lines: &[&'a str]) -> Option<(f64, Vec<(u32, Counters<'a>)>)> {
    let (uptime, rest) = lines.split_first()?;
    let read = rest
        .iter()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(' ').collect();
            let &[pid, state, parent, flags, user, kernel, threads, started] = fields.as_slice()
            else {
                return None;
            };
            let ticks = user
                .parse::<u64>()
                .ok()?
                .saturating_add(kernel.parse().ok()?);
            Some((
                pid.parse().ok()?,
                Counters {
                    state,
                    parent: parent.parse().ok()?,
                    flags: flags.parse().ok()?,
                    cpu_ticks: ticks,
                    threads: threads.parse().ok()?,
                    started_ticks: started.parse().ok()?,
                },
            ))
        })
        .collect();
    Some((uptime.parse().ok()?, read))
}

/// Номер процесса из строки «==> /proc/НОМЕР/cmdline <==».
fn header(line: &str) -> Option<u32> {
    line.strip_prefix("==> /proc/")?
        .strip_suffix("/cmdline <==")?
        .parse()
        .ok()
}

/// Начало командной строки каждого процесса, как его отдал сервер.
///
/// Командную строку процесс пишет себе сам и может вставить в неё заголовок
/// чужой. Настоящий заголовок есть у каждого процесса, поэтому номер с двумя
/// заголовками подделан, и его команды здесь нет.
fn commands(lines: &[&str]) -> HashMap<u32, String> {
    let mut found: HashMap<u32, String> = HashMap::new();
    let mut forged = HashSet::new();
    let mut current = None;
    for line in lines {
        if let Some(pid) = header(line) {
            if found.insert(pid, String::new()).is_some() {
                forged.insert(pid);
            }
            current = Some(pid);
        } else if let Some(text) = current.and_then(|pid| found.get_mut(&pid)) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(line);
        }
    }
    found.retain(|pid, _| !forged.contains(pid));
    found
}

/// Командная строка для показа: слова через пробел, без управляющих знаков.
/// `None`, если её нет.
fn readable(raw: &str) -> Option<String> {
    let text: String = raw
        .chars()
        .map(|sign| if sign.is_control() { ' ' } else { sign })
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Полное имя программы вместо обрезанного ядром, если оно видно в команде.
fn full_name(name: &str, command: Option<&String>) -> String {
    let program = command
        .and_then(|raw| raw.split('\0').next())
        .and_then(|path| path.rsplit('/').next())
        .filter(|program| {
            name.len() == KERNEL_NAME
                && program.starts_with(name)
                && !program.contains(|sign: char| sign.is_control() || sign.is_whitespace())
        });
    program.unwrap_or(name).to_string()
}

/// Разбирает список процессов. `None` — счётчиков в ответе нет.
///
/// Процесс, который закончился посреди чтения и попал не во все части, в список
/// не входит.
pub(super) fn list(output: &str, mark: &str) -> Option<ProcessList> {
    let parts = sections(output, mark);
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let (uptime_seconds, now) = counters(lines("counters"))?;
    let earlier = counters(lines("earlier"));
    let before: HashMap<(u32, u64), u64> = earlier
        .iter()
        .flat_map(|(_, read)| read)
        .map(|(pid, one)| ((*pid, one.started_ticks), one.cpu_ticks))
        .collect();
    let status: HashMap<u32, (u32, Option<u64>, &str)> = lines("status")
        .iter()
        .filter_map(|line| {
            let mut fields = line.splitn(4, ' ');
            let pid = fields.next()?.parse().ok()?;
            let user = fields.next()?.parse().ok()?;
            let memory = fields.next()?.parse().ok();
            Some((pid, (user, memory, fields.next()?)))
        })
        .collect();
    let users: HashMap<u32, &str> = lines("users")
        .iter()
        .filter_map(|line| {
            let (id, name) = line.split_once(' ')?;
            Some((id.parse().ok()?, name))
        })
        .collect();
    // Первый в этом пути — сам скрипт: его уже нет, и показывать его незачем.
    let mut path = lines("path").iter().filter_map(|line| line.parse().ok());
    let reader: Option<u32> = path.next();
    let path: HashSet<u32> = path.collect();
    let commands = commands(lines("commands"));
    let mut clock = lines("clock")
        .first()
        .copied()
        .unwrap_or_default()
        .split(' ')
        .map(|word| word.parse::<u64>().ok().filter(|value| *value > 0));
    let mut next = || clock.next().flatten();
    let (ticks, cores, memory) = (next(), next(), next());
    let processes = now
        .into_iter()
        .filter(|(pid, _)| reader != Some(*pid))
        .filter_map(|(pid, one)| {
            let &(user_id, memory, name) = status.get(&pid)?;
            let raw = commands.get(&pid);
            Some(ProcessInfo {
                pid,
                started_ticks: one.started_ticks,
                parent: one.parent,
                name: full_name(name, raw),
                command: raw.and_then(|raw| readable(raw)),
                user_id,
                user: users.get(&user_id).map(|name| name.to_string()),
                state: state(one.state, one.threads),
                kernel: one.flags & KERNEL_THREAD != 0,
                threads: one.threads,
                cpu_ticks: one.cpu_ticks,
                earlier_cpu_ticks: before.get(&(pid, one.started_ticks)).copied(),
                memory_bytes: memory.map(|kilobytes: u64| kilobytes.saturating_mul(1024)),
                guards_access: pid != 1 && path.contains(&pid),
            })
        })
        .collect();
    Some(ProcessList {
        processes,
        uptime_seconds,
        earlier_uptime_seconds: earlier.map(|(uptime, _)| uptime),
        ticks_per_second: ticks
            .and_then(|ticks| ticks.try_into().ok())
            .unwrap_or(USUAL_TICKS),
        cores: cores.and_then(|cores| cores.try_into().ok()),
        memory_total_bytes: memory.map(|kilobytes| kilobytes.saturating_mul(1024)),
        own_only: lines("view").first().is_some_and(|line| {
            line.split_once(' ')
                .is_some_and(|(id, all)| id != "0" && all == "no")
        }),
    })
}

/// Разбирает сведения о процессе.
pub(super) fn details(output: &str, mark: &str) -> ProcessDetails {
    let parts = sections(output, mark);
    let text = |name: &str| {
        let whole = parts
            .get(name)
            .map(|lines| lines.join("\n"))
            .unwrap_or_default();
        readable(&whole)
    };
    let group = text("group").unwrap_or_default();
    ProcessDetails {
        command: text("command"),
        folder: text("folder"),
        program: text("program"),
        unit: unit_of(&group),
        container: container_of(&group).map(|(engine, id)| ProcessContainer { engine, id }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_group::{ContainerEngine, SystemdUnit};

    /// Ответ сервера: PID 1, поток ядра, sshd подключения, служба с длинным
    /// именем, зомби, подделка и процесс, закончившийся посреди чтения.
    const ANSWER: &str = "M earlier\n999.50\n1 S 0 4194560 10 5 1 7\n70 R 1 4194304 100 0 3 5000\n80 S 1 4194304 9 0 1 1\nM counters\n1000.00\n1 S 0 4194560 10 5 1 7\n2 S 0 2129984 0 9 1 7\n40 S 1 4194560 1 1 1 60\n70 R 1 4194304 140 8 3 5000\n80 S 1 4194304 1 0 1 6000\n90 Z 70 4194304 0 0 1 7000\n91 S 1 4194304 0 0 1 7100\n200 S 40 4194304 0 0 1 9000\n99 S 1 4194304 0 0 1 7200\nM status\n200 1000 5 sh\n1 0 9000 systemd\n2 0 - kthreadd\n40 0 700 sshd\n70 113 204800 a-long-service-\n80 113 10 odd) \\n name\n90 5000 - gone\n91 0 5 forger\nM clock\n100 4 8000000\nM view\n1000 yes\nM path\n200\n40\n1\nM users\n0 root\n113 averyverylongname\nM commands\n==> /proc/1/cmdline <==\n/sbin/init\0splash\0\n==> /proc/2/cmdline <==\n\n==> /proc/40/cmdline <==\nsshd: root [priv]\n==> /proc/70/cmdline <==\n/usr/bin/a-long-service-name\0--one\0two\nlines\0\n==> /proc/91/cmdline <==\nx\n==> /proc/80/cmdline <==\nforged\n==> /proc/80/cmdline <==\nreal\0\n";

    /// Процесс списка по номеру.
    fn at(list: &ProcessList, pid: u32) -> &ProcessInfo {
        list.processes.iter().find(|one| one.pid == pid).unwrap()
    }

    /// Поля собраны из всех частей, а имена целы.
    #[test]
    fn a_process_is_put_together_from_the_parts() {
        let list = list(ANSWER, "M").unwrap();
        assert_eq!(
            (list.uptime_seconds, list.earlier_uptime_seconds),
            (1000.0, Some(999.5))
        );
        assert_eq!((list.ticks_per_second, list.cores), (100, Some(4)));
        assert_eq!(list.memory_total_bytes, Some(8_192_000_000));
        assert!(!list.own_only);
        assert_eq!(
            at(&list, 70),
            &ProcessInfo {
                pid: 70,
                started_ticks: 5000,
                parent: 1,
                name: "a-long-service-name".to_string(),
                command: Some("/usr/bin/a-long-service-name --one two lines".to_string()),
                user_id: 113,
                user: Some("averyverylongname".to_string()),
                state: ProcessState::Running,
                kernel: false,
                threads: 3,
                cpu_ticks: 148,
                earlier_cpu_ticks: Some(100),
                memory_bytes: Some(204_800 * 1024),
                guards_access: false,
            }
        );
    }

    /// Чего сервер не сообщил, то неизвестно, а не равно нулю.
    #[test]
    fn what_is_not_told_is_unknown() {
        let list = list(ANSWER, "M").unwrap();
        let thread = at(&list, 2);
        assert!(thread.kernel);
        assert_eq!((thread.memory_bytes, &thread.command), (None, &None));
        let zombie = at(&list, 90);
        assert_eq!((zombie.state, &zombie.user), (ProcessState::Zombie, &None));
        // Закончился между чтениями: в части status его уже нет.
        assert!(list.processes.iter().all(|one| one.pid != 99));
    }

    /// Зомби — это когда не работает ни один поток, а не только главный.
    #[test]
    fn a_process_without_its_main_thread_is_alive() {
        assert_eq!(state("Z", 1), ProcessState::Zombie);
        assert_eq!(state("Z", 2), ProcessState::Headless);
        assert_eq!(state("S", 2), ProcessState::Sleeping);
    }

    /// Счётчики прежнего процесса с тем же номером новому не достаются.
    #[test]
    fn a_reused_number_has_no_earlier_counters() {
        assert_eq!(at(&list(ANSWER, "M").unwrap(), 80).earlier_cpu_ticks, None);
    }

    /// Поддельный заголовок не подменяет чужую команду.
    #[test]
    fn a_forged_command_is_not_shown() {
        let list = list(ANSWER, "M").unwrap();
        let victim = at(&list, 80);
        assert_eq!(
            (victim.name.as_str(), &victim.command),
            ("odd) \\n name", &None)
        );
        assert_eq!(at(&list, 91).command.as_deref(), Some("x"));
    }

    /// Подключение идёт через sshd; PID 1 защищён сам по себе.
    #[test]
    fn the_way_of_the_connection_is_marked() {
        let list = list(ANSWER, "M").unwrap();
        let guards: Vec<u32> = list
            .processes
            .iter()
            .filter(|one| one.guards_access)
            .map(|one| one.pid)
            .collect();
        assert_eq!(guards, [40]);
        // Сам скрипт чтения в список не входит.
        assert!(list.processes.iter().all(|one| one.pid != 200));
    }

    /// Без счётчиков ответа нет, а без часов берутся обычные тики.
    #[test]
    fn a_poor_answer_is_not_an_empty_list() {
        assert_eq!(list("M status\n1 0 9 init\n", "M"), None);
        let poor = list("M counters\n5.0\nM clock\n- - -\nM view\n1000 no\n", "M").unwrap();
        assert_eq!((poor.ticks_per_second, poor.cores), (100, None));
        assert!(poor.own_only);
        assert_eq!(poor.earlier_uptime_seconds, None);
        assert!(
            !list("M counters\n5.0\nM view\n0 no\n", "M")
                .unwrap()
                .own_only
        );
    }

    /// Служба, контейнер и пустые сведения.
    #[test]
    fn details_name_the_unit_or_the_container() {
        let service = details(
            "M group\n/system.slice/nginx.service\nM folder\n/srv/my app\nM program\n/usr/sbin/nginx (deleted)\nM command\nnginx:\0worker\0\n",
            "M",
        );
        assert_eq!(
            service,
            ProcessDetails {
                command: Some("nginx: worker".to_string()),
                folder: Some("/srv/my app".to_string()),
                program: Some("/usr/sbin/nginx (deleted)".to_string()),
                unit: Some(SystemdUnit {
                    name: "nginx.service".to_string(),
                    user: false
                }),
                container: None,
            }
        );
        let id = "a".repeat(64);
        let inside = details(
            &format!("M group\n/docker/{id}\nM folder\nM program\n"),
            "M",
        );
        assert_eq!(
            (inside.container, inside.folder, inside.command),
            (
                Some(ProcessContainer {
                    engine: ContainerEngine::Docker,
                    id: "a".repeat(12)
                }),
                None,
                None
            )
        );
    }
}
