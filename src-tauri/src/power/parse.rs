//! Разбор того, что сервер говорит о перезагрузке: ответ `power_state.sh` и
//! строки logind.

use crate::package_manager;
use crate::power::{
    AccessAutostart, BootSign, PlanReading, PowerKind, PowerPlan, PowerState, ShutdownHolder,
    SignedIn,
};
use crate::reboot_need;
use crate::script_output::sections;

/// Слово logind и имя команды systemctl для вида.
pub(super) fn word(kind: PowerKind) -> &'static str {
    match kind {
        PowerKind::Reboot => "reboot",
        PowerKind::PowerOff => "poweroff",
    }
}

/// Поле ответа busctl: строка в кавычках или число.
#[derive(Debug, PartialEq, Eq)]
enum Field {
    Text(String),
    Bare(String),
}

impl Field {
    /// Содержимое строки; `None` для числа.
    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Bare(_) => None,
        }
    }

    /// Число; `None` для строки.
    fn number(&self) -> Option<u64> {
        match self {
            Self::Text(_) => None,
            Self::Bare(word) => word.parse().ok(),
        }
    }
}

/// Делит ответ busctl на поля. Строки он пишет в кавычках, а всё, кроме печатных
/// знаков ASCII, — через обратную черту: `\n`, `\"`, `\320\236`. Первым идёт тип
/// ответа. `None` — ответ оборван посреди строки.
fn fields(line: &str) -> Option<Vec<Field>> {
    let mut found = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() {
        if let Some(quoted) = rest.strip_prefix('"') {
            let (text, after) = quoted_text(quoted)?;
            found.push(Field::Text(text));
            rest = after.trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            found.push(Field::Bare(rest[..end].to_string()));
            rest = rest[end..].trim_start();
        }
    }
    Some(found)
}

/// Читает строку до закрывающей кавычки и отдаёт её вместе с остатком.
fn quoted_text(quoted: &str) -> Option<(String, &str)> {
    let mut bytes = Vec::new();
    let mut at = 0;
    let raw = quoted.as_bytes();
    loop {
        match *raw.get(at)? {
            b'"' => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                return Some((text, &quoted[at + 1..]));
            }
            b'\\' => {
                let sign = *raw.get(at + 1)?;
                let (byte, length) = match sign {
                    b'0'..=b'7' => {
                        let digits = quoted.get(at + 1..at + 4)?;
                        (u8::from_str_radix(digits, 8).ok()?, 4)
                    }
                    b'n' => (b'\n', 2),
                    b't' => (b'\t', 2),
                    b'r' => (b'\r', 2),
                    b'a' | b'b' | b'f' | b'v' => (b' ', 2),
                    other => (other, 2),
                };
                bytes.push(byte);
                at += length;
            }
            byte => {
                bytes.push(byte);
                at += 1;
            }
        }
    }
}

/// Назначенное по свойствам `ScheduledShutdown` и `WallMessage`.
fn plan(scheduled: Option<&str>, message: Option<&str>) -> PlanReading {
    let Some(found) = scheduled.and_then(fields) else {
        return PlanReading::Unknown;
    };
    let [_, kind, at, ..] = found.as_slice() else {
        return PlanReading::Unknown;
    };
    let (Some(word), Some(at_micros)) = (kind.text(), at.number()) else {
        return PlanReading::Unknown;
    };
    if word.is_empty() {
        return PlanReading::Nothing;
    }
    let message = message
        .and_then(fields)
        .and_then(|found| found.get(1).and_then(Field::text).map(str::to_string))
        .unwrap_or_default();
    PlanReading::Planned {
        plan: PowerPlan {
            kind: match word {
                "reboot" => Some(PowerKind::Reboot),
                "poweroff" => Some(PowerKind::PowerOff),
                _ => None,
            },
            word: word.to_string(),
            at_micros,
            message,
        },
    }
}

/// Программы, которые не дают выключить сервер, из ответа `ListInhibitors`: что,
/// кто, почему, как, пользователь и процесс каждой. Просьба подождать несколько
/// секунд (`delay`) не считается: так живёт сам systemd.
fn holders(answer: &str) -> Vec<ShutdownHolder> {
    let Some(found) = fields(answer) else {
        return Vec::new();
    };
    found
        .get(2..)
        .unwrap_or_default()
        .as_chunks::<6>()
        .0
        .iter()
        .filter_map(|one| {
            let [what, who, why, mode] = [0, 1, 2, 3].map(|index| one[index].text());
            let blocks = what?.split(':').any(|word| word == "shutdown") && mode? == "block";
            blocks.then(|| ShutdownHolder {
                who: who.unwrap_or_default().to_string(),
                why: why.unwrap_or_default().to_string(),
            })
        })
        .collect()
}

/// Кто работает за терминалом, по строке `who`: имя, терминал, время и адрес в
/// скобках. BusyBox печатает заголовок, а адрес пишет без скобок последним.
fn signed_in(line: &str) -> Option<SignedIn> {
    let mut words = line.split_whitespace();
    let name = words.next().filter(|name| *name != "USER")?;
    let rest: Vec<&str> = words.collect();
    let terminal = rest
        .iter()
        .find(|word| word.starts_with("pts/") || word.starts_with("tty"))
        .or(rest.first())
        .copied()?;
    let from = line
        .trim_end()
        .strip_suffix(')')
        .and_then(|line| line.rsplit_once('('))
        .map(|(_, from)| from.to_string())
        .unwrap_or_default();
    Some(SignedIn {
        name: name.to_string(),
        terminal: terminal.to_string(),
        from,
    })
}

/// Признак загрузки по двум строкам `boot_sign`; `None` — сервер его не назвал.
pub(super) fn boot_sign<'a>(mut lines: impl Iterator<Item = &'a str>) -> Option<BootSign> {
    let boot_id = lines.next()?.trim().to_string();
    let started = lines.next().unwrap_or_default().trim().to_string();
    (!boot_id.is_empty()).then_some(BootSign {
        boot_id,
        init_started: started,
    })
}

/// Разбирает ответ `power_state.sh`; `None` — ответ не дошёл до конца.
pub(super) fn state(output: &str, mark: &str) -> Option<PowerState> {
    let parts = sections(output, mark);
    parts.get("end")?;
    let first = |name: &str| {
        parts
            .get(name)
            .and_then(|lines| lines.first())
            .map(|line| line.trim())
    };
    Some(PowerState {
        server_time: first("clock")?.parse().ok()?,
        boot: boot_sign(parts.get("boot")?.iter().copied())?,
        keeps_time: first("timer") == Some("logind"),
        plan: plan(first("plan"), first("plan-message")),
        login_closed: parts.contains_key("closed"),
        people: parts
            .get("people")
            .map(|lines| lines.iter().filter_map(|line| signed_in(line)).collect()),
        holders: first("holding").map(holders).unwrap_or_default(),
        work: package_manager::work(first("work").unwrap_or_default()),
        interrupted: parts.contains_key("interrupted"),
        access_unit: first("access")
            .filter(|unit| !unit.is_empty())
            .map(str::to_string),
        autostart: match first("autostart") {
            Some("yes") => AccessAutostart::Yes,
            Some("no") => AccessAutostart::No,
            _ => AccessAutostart::Unknown,
        },
        reboot: reboot_need::judge(&parts),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package_manager::PackageWork;
    use crate::reboot_need::RebootNeed;

    /// Ответы взяты с systemd 252 и 257.
    #[test]
    fn what_logind_says_is_read() {
        let planned = |answer: &str, message: &str| plan(Some(answer), Some(message));
        assert_eq!(
            planned(
                r#"(st) "reboot" 1798239256941568"#,
                r#"s "\320\236\320\261 <b> \"hi\" \\ a\nb""#
            ),
            PlanReading::Planned {
                plan: PowerPlan {
                    kind: Some(PowerKind::Reboot),
                    word: "reboot".to_string(),
                    at_micros: 1_798_239_256_941_568,
                    message: "Об <b> \"hi\" \\ a\nb".to_string(),
                }
            }
        );
        assert_eq!(
            planned(r#"(st) "" 18446744073709551615"#, r#"s "left over""#),
            PlanReading::Nothing
        );
        assert!(matches!(
            planned(r#"(st) "kexec" 5"#, "s \"\""),
            PlanReading::Planned { plan } if plan.kind.is_none() && plan.word == "kexec"
        ));
        for broken in ["", "(st)", r#"(st) "reboot"#, r#"(st) reboot 5"#] {
            assert_eq!(planned(broken, ""), PlanReading::Unknown, "{broken}");
        }
        assert_eq!(plan(None, None), PlanReading::Unknown);
    }

    /// Имя программы может содержать что угодно, в том числе слова ответа.
    #[test]
    fn only_programs_that_block_the_shutdown_are_named() {
        let answer = r#"a(ssssuu) 4 "shutdown:sleep" "my \"backup\" block" "two\nlines" "block" 0 208 "sleep" "x" "shutdown" "block" 0 1 "shutdown" "Unattended Upgrades" "Stop ongoing upgrades" "delay" 0 2 "handle-power-key" "y" "z" "block" 0 3"#;
        assert_eq!(
            holders(answer),
            [ShutdownHolder {
                who: "my \"backup\" block".to_string(),
                why: "two\nlines".to_string(),
            }]
        );
        assert!(holders("a(ssssuu) 0").is_empty());
        assert!(holders(r#"a(ssssuu) 1 "shutdown"#).is_empty());
    }

    /// Debian 12, Debian 13 и BusyBox печатают разное.
    #[test]
    fn people_are_read_from_every_who() {
        let found = |line: &str| {
            signed_in(line).map(|one| format!("{} {} {}", one.name, one.terminal, one.from))
        };
        assert_eq!(
            found("plain    pts/0        2026-12-25 22:44 (172.17.0.1)").as_deref(),
            Some("plain pts/0 172.17.0.1")
        );
        assert_eq!(
            found("plain    sshd pts/1   Dec 25 22:46 (127.0.0.1)").as_deref(),
            Some("plain pts/1 127.0.0.1")
        );
        assert_eq!(
            found("root     tty1         Dec 25 22:46").as_deref(),
            Some("root tty1 ")
        );
        assert_eq!(found("USER\t\tTTY\t\tIDLE\tTIME\t\t HOST").as_deref(), None);
        assert_eq!(found(""), None);
    }

    /// Полный ответ Debian с logind.
    const DEBIAN: &str = "M clock\n1798239000\nM boot\n46589b53-06dc\n36153116\nM timer\nlogind\nM plan\n(st) \"poweroff\" 1798239900000000\nM plan-message\ns \"bye\"\nM holding\na(ssssuu) 0\nM closed\nM people\nplain pts/0 2026-12-25 22:44 (10.0.0.2)\nM interrupted\nM work\nbusy apt-get\nM access\nssh.service\nM autostart\nno\nM kernel-running\n6.1.0-9-amd64\nM end\n";

    /// Каждая часть попадает на своё место.
    #[test]
    fn the_whole_state_is_read() {
        let found = state(DEBIAN, "M").unwrap();
        assert_eq!(found.server_time, 1_798_239_000);
        assert_eq!(found.boot.init_started, "36153116");
        assert!(found.keeps_time && found.login_closed && found.interrupted);
        assert!(
            matches!(&found.plan, PlanReading::Planned { plan } if plan.kind == Some(PowerKind::PowerOff))
        );
        assert_eq!(found.people.map(|people| people.len()), Some(1));
        assert_eq!(
            found.work,
            PackageWork::Busy {
                program: Some("apt-get".to_string())
            }
        );
        assert_eq!(found.access_unit.as_deref(), Some("ssh.service"));
        assert_eq!(found.autostart, AccessAutostart::No);
        assert!(matches!(found.reboot, RebootNeed::Unknown { .. }));
    }

    /// Чего сервер не сказал, то неизвестно, а оборванный ответ — не ответ.
    #[test]
    fn what_was_not_said_is_unknown() {
        assert!(state(DEBIAN.trim_end_matches("M end\n"), "M").is_none());
        let bare = state("M clock\n5\nM boot\nid\n\nM timer\nnone\nM access\n\nM autostart\nunknown\nM kernel-running\n6\nM end\n", "M").unwrap();
        assert!(!bare.keeps_time);
        assert_eq!(bare.plan, PlanReading::Unknown);
        assert_eq!((bare.people, bare.access_unit), (None, None));
        assert_eq!(bare.work, PackageWork::Unknown);
        assert_eq!(bare.autostart, AccessAutostart::Unknown);
    }
}
