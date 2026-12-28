//! Программы, которые работают с файлами, заменёнными при обновлении: исправление
//! установлено, но на них не действует.

use crate::models::ServerProfile;
use crate::process_group::{container_of, unit_of};
use crate::script_output::{new_mark, sections};
use crate::security::{OutdatedOwner, OutdatedProgram, OutdatedPrograms};
use crate::ssh::Limits;
use crate::ssh::SshClient;
use crate::storage::Store;
use crate::sudo::{read_root_script, root_gap, RootGap};
use crate::sudo::{MeasureGap, RightsGap};
use crate::AppError;
use std::collections::BTreeSet;

/// Скрипт поиска; тот же файл проверяют сценарии в `scripts/access/`.
const SCRIPT: &str = include_str!("../scripts/outdated_programs.sh");
/// Предел вывода: после обновления `libc` строка будет у каждого процесса и
/// каждой его библиотеки.
const OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
/// Службы сервера, которые нельзя перезапустить отдельно: без шины D-Bus перестают
/// отвечать systemd и logind.
const RESTART_WITH_SERVER: [&str; 2] = ["dbus.service", "dbus-broker.service"];

/// Причина, по которой чужие процессы не прочитаны.
fn told(gap: RootGap) -> MeasureGap {
    let (reason, detail) = match gap {
        RootGap::NeedsRoot(detail) => (RightsGap::NeedsRoot, detail),
        RootGap::PasswordMissing => (RightsGap::PasswordMissing, String::new()),
        RootGap::PasswordRejected => (RightsGap::PasswordRejected, String::new()),
    };
    MeasureGap { reason, detail }
}

/// Читает процессы от root, а без него — от пользователя соединения.
pub(super) fn read(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
) -> Result<OutdatedPrograms, AppError> {
    let gap = root_gap(client, profile, store)?.map(told);
    let mark = new_mark();
    let output = if gap.is_some() {
        client.read_script(SCRIPT, &[&mark], Limits::of_output(OUTPUT_LIMIT))?
    } else {
        read_root_script(
            client,
            profile,
            store,
            SCRIPT,
            &[&mark],
            Limits::of_output(OUTPUT_LIMIT),
        )?
    };
    Ok(parse(&output, &mark, gap))
}

/// Кому принадлежит процесс; `None` — контейнеру: его файлы обновляют не здесь.
fn owner_of(pid: &str, group: &str) -> Option<OutdatedOwner> {
    if container_of(group).is_some() {
        return None;
    }
    if pid == "1" {
        return Some(OutdatedOwner::System);
    }
    if let Some(unit) = unit_of(group) {
        return Some(
            if !unit.user && RESTART_WITH_SERVER.contains(&unit.name.as_str()) {
                OutdatedOwner::System
            } else {
                OutdatedOwner::Service { unit }
            },
        );
    }
    let session = group.split('/').any(|part| {
        (part.starts_with("session-") && part.ends_with(".scope"))
            || (part.starts_with("user@") && part.ends_with(".service"))
    });
    Some(if session {
        OutdatedOwner::Session
    } else {
        OutdatedOwner::Other
    })
}

/// Складывает строки скрипта: одна запись на программу одного владельца.
fn parse(output: &str, mark: &str, gap: Option<MeasureGap>) -> OutdatedPrograms {
    /// Программа, пока её процессы и файлы ещё собираются.
    struct Found<'a> {
        owner: OutdatedOwner,
        name: &'a str,
        pids: BTreeSet<&'a str>,
        files: BTreeSet<&'a str>,
    }
    let parts = sections(output, mark);
    let lines = |name: &str| parts.get(name).map(Vec::as_slice).unwrap_or_default();
    let mut found: Vec<Found> = Vec::new();
    for line in lines("programs") {
        let fields: Vec<&str> = line.splitn(4, '\t').collect();
        let &[pid, group, name, file] = fields.as_slice() else {
            continue;
        };
        let Some(owner) = owner_of(pid, group) else {
            continue;
        };
        let known = found
            .iter()
            .position(|one| one.owner == owner && one.name == name);
        let at = known.unwrap_or_else(|| {
            found.push(Found {
                owner,
                name,
                pids: BTreeSet::new(),
                files: BTreeSet::new(),
            });
            found.len() - 1
        });
        found[at].pids.insert(pid);
        found[at].files.insert(file);
    }
    let unread = lines("unread").first().copied();
    OutdatedPrograms {
        // Без последней строки или с непрочитанными процессами список неполон.
        complete: parts.contains_key("end") && unread == Some("0"),
        gap,
        programs: found
            .into_iter()
            .map(|one| OutdatedProgram {
                owner: one.owner,
                name: one.name.to_string(),
                processes: u32::try_from(one.pids.len()).unwrap_or(u32::MAX),
                files: one.files.into_iter().map(str::to_string).collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_group::SystemdUnit;

    /// Процессы одной службы складываются в строку, контейнер не назван, а
    /// первый процесс, шина и сеанс отличены от служб.
    #[test]
    fn programs_are_grouped_by_who_runs_them() {
        let id = "a".repeat(64);
        let output = format!(
            "M unread\n0\nM programs\n\
             1\t/init.scope\tsystemd\t/usr/lib/libc.so.6\n\
             10\t/system.slice/web.service\tweb\t/usr/lib/libssl.so.3\n\
             10\t/system.slice/web.service\tweb\t/usr/lib/libc.so.6\n\
             11\t/system.slice/web.service\tweb\t/usr/lib/libssl.so.3\n\
             20\t/system.slice/dbus.service\tdbus-daemon\t/usr/lib/libc.so.6\n\
             30\t/system.slice/docker-{id}.scope\tinside\t/usr/lib/libc.so.6\n\
             40\t/user.slice/user-1000.slice/session-3.scope\tbash\t/usr/lib/libc.so.6\n\
             41\t/user.slice/user-1000.slice/user@1000.service/init.scope\tsystemd\t/usr/lib/libc.so.6\n\
             42\t/user.slice/user-1000.slice/user@1000.service/app.slice/dbus.service\tdbus-daemon\t/usr/lib/libc.so.6\n\
             50\t/\tcrond\t/lib/ld-musl-aarch64.so.1\n\
             M end\n"
        );
        let read = parse(&output, "M", None);
        assert!(read.complete);
        let service = OutdatedOwner::Service {
            unit: SystemdUnit {
                name: "web.service".to_string(),
                user: false,
            },
        };
        // Шина пользователя перезапускается вместе с его сеансом, а не с сервером.
        let own_bus = OutdatedOwner::Service {
            unit: SystemdUnit {
                name: "dbus.service".to_string(),
                user: true,
            },
        };
        let owners: Vec<_> = read
            .programs
            .iter()
            .map(|one| (&one.owner, one.name.as_str(), one.processes))
            .collect();
        assert_eq!(
            owners,
            [
                (&OutdatedOwner::System, "systemd", 1),
                (&service, "web", 2),
                (&OutdatedOwner::System, "dbus-daemon", 1),
                (&OutdatedOwner::Session, "bash", 1),
                (&OutdatedOwner::Session, "systemd", 1),
                (&own_bus, "dbus-daemon", 1),
                (&OutdatedOwner::Other, "crond", 1),
            ]
        );
        assert_eq!(
            read.programs[1].files,
            ["/usr/lib/libc.so.6", "/usr/lib/libssl.so.3"]
        );
    }

    /// Непрочитанные процессы и оборванный ответ не выдаются за полный список.
    #[test]
    fn a_partial_answer_is_not_a_whole_one() {
        for output in [
            "M unread\n7\nM programs\nM end\n",
            "M unread\n0\nM programs\n",
            "",
        ] {
            assert!(!parse(output, "M", None).complete, "{output:?}");
        }
    }
}
