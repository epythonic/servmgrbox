//! Нужна ли серверу перезагрузка и почему; общее для «Пакетов» и «Обслуживания».
//!
//! Отметку о перезагрузке ставят не все: на чистом Debian её не создаёт ни одна
//! программа. Поэтому «не нужна» говорится, только если это сказал сам сервер, а
//! без признаков ответ — «неизвестно».

use crate::models::{RebootNeed, RebootReason};
use std::cmp::Ordering;
use std::collections::HashMap;

/// Функция `reboot_need`, которая печатает признаки. Стоит перед скриптом, у
/// которого есть функция `part`; её проверяют сценарии в `scripts/access/`.
pub(crate) const SCRIPT: &str = include_str!("scripts/reboot_need.sh");

/// Делит версию ядра на номер и вид: `6.1.0-59-cloud-arm64` — это
/// `[6, 1, 0, 59]` и `cloud-arm64`.
fn parted(version: &str) -> (Vec<u64>, &str) {
    let end = version
        .char_indices()
        .find(|(at, sign)| {
            let after = version[at + sign.len_utf8()..].chars().next();
            let separator = matches!(sign, '.' | '-' | '+' | '_');
            let word_follows = !after.is_some_and(|next| next.is_ascii_digit());
            !sign.is_ascii_digit() && (!separator || word_follows)
        })
        .map_or(version.len(), |(at, _)| at);
    let numbers = version[..end]
        .split(|sign: char| !sign.is_ascii_digit())
        .filter_map(|number| number.parse().ok())
        .collect();
    (
        numbers,
        version[end..].trim_start_matches(['.', '-', '+', '_']),
    )
}

/// Самое новое из установленных ядер того же вида, если оно новее работающего.
/// Ядро другого вида (`cloud`, `rt`) стоит рядом для другой цели и поводом не
/// бывает.
fn newer(running: &str, files: &[&str]) -> Option<String> {
    let (now, kind) = parted(running);
    if now.is_empty() {
        return None;
    }
    files
        .iter()
        .map(|file| (parted(file), *file))
        .filter(|((number, other), _)| *other == kind && number.cmp(&now) == Ordering::Greater)
        .max_by(|((one, _), _), ((two, _), _)| one.cmp(two))
        .map(|(_, file)| file.to_string())
}

/// Решает по частям, которые напечатала функция `reboot_need`.
pub(crate) fn judge(parts: &HashMap<&str, Vec<&str>>) -> RebootNeed {
    let lines = |name: &str| -> Vec<&str> {
        parts
            .get(name)
            .into_iter()
            .flatten()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .collect()
    };
    let running = lines("kernel-running")
        .first()
        .copied()
        .unwrap_or_default()
        .to_string();
    let because = |reason| RebootNeed::Needed {
        running: running.clone(),
        reason,
    };
    if parts.contains_key("reboot-flag") {
        return because(RebootReason::Flag {
            packages: lines("reboot-flag")
                .into_iter()
                .map(str::to_string)
                .collect(),
        });
    }
    // Ядро контейнера принадлежит хозяину: файлы внутри о нём не говорят.
    if !parts.contains_key("kernel-shared") && !running.is_empty() {
        let installed = lines("kernel-files");
        if let Some(installed) = newer(&running, &installed) {
            return because(RebootReason::NewerKernel { installed });
        }
        let modules = lines("kernel-modules");
        if !modules.is_empty() && !modules.contains(&running.as_str()) {
            return because(RebootReason::KernelRemoved);
        }
    }
    match lines("reboot-tool").first().copied() {
        Some("1") => because(RebootReason::Tool),
        Some("0") => RebootNeed::NotNeeded { running },
        _ => RebootNeed::Unknown { running },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script_output::sections;

    /// Решение по выводу скрипта с меткой `M`.
    fn judged(output: &str) -> RebootNeed {
        judge(&sections(output, "M"))
    }

    /// Имена взяты из пакетов Debian 12, Ubuntu 24.04, Alpine 3 и RHEL 9.
    #[test]
    fn kernel_versions_are_split_into_a_number_and_a_kind() {
        for (version, number, kind) in [
            ("6.1.0-59-arm64", vec![6, 1, 0, 59], "arm64"),
            ("6.1.0-47-cloud-arm64", vec![6, 1, 0, 47], "cloud-arm64"),
            ("6.8.0-31-generic", vec![6, 8, 0, 31], "generic"),
            ("6.11.0-1014-aws", vec![6, 11, 0, 1014], "aws"),
            ("7.3.11-0-virt", vec![7, 3, 11, 0], "virt"),
            (
                "5.14.0-427.13.1.el9_4.x86_64",
                vec![5, 14, 0, 427, 13, 1],
                "el9_4.x86_64",
            ),
            ("6.1.21+", vec![6, 1, 21], ""),
            ("7.0.14-linuxkit", vec![7, 0, 14], "linuxkit"),
            ("ядро", vec![], "ядро"),
        ] {
            assert_eq!(parted(version), (number, kind), "{version}");
        }
    }

    /// Новее — по числам, а не по буквам, и только того же вида.
    #[test]
    fn only_a_newer_kernel_of_the_same_kind_counts() {
        let files = [
            "6.1.0-9-amd64",
            "6.1.0-59-amd64",
            "6.1.0-60-cloud-amd64",
            "6.1.0-58-amd64",
        ];
        assert_eq!(
            newer("6.1.0-9-amd64", &files).as_deref(),
            Some("6.1.0-59-amd64")
        );
        assert_eq!(newer("6.1.0-59-amd64", &files), None);
        assert_eq!(newer("6.1.0-61-amd64", &files), None);
        // Файл без номера в имени (`vmlinuz-virt` на Alpine) ничего не говорит.
        assert_eq!(newer("7.3.11-0-virt", &["virt", "lts"]), None);
        assert_eq!(newer("", &files), None);
    }

    /// Отметка сервера сильнее остального и называет пакеты.
    #[test]
    fn the_flag_of_the_server_is_told_with_its_packages() {
        assert_eq!(
            judged("M kernel-running\n6.1.0-9-amd64\nM kernel-shared\nM reboot-flag\nlibc6\nlinux-image-6.1.0-59-amd64\nM reboot-tool\n0\n"),
            RebootNeed::Needed {
                running: "6.1.0-9-amd64".to_string(),
                reason: RebootReason::Flag {
                    packages: vec!["libc6".to_string(), "linux-image-6.1.0-59-amd64".to_string()]
                },
            }
        );
    }

    /// Ядро заменено: на Alpine папка прежнего исчезает при обновлении.
    #[test]
    fn a_replaced_kernel_is_noticed() {
        let running = |rest: &str| judged(&format!("M kernel-running\n7.3.10-0-virt\n{rest}"));
        assert!(matches!(
            running("M kernel-modules\n7.3.11-0-virt\nM kernel-files\nvirt\n"),
            RebootNeed::Needed {
                reason: RebootReason::KernelRemoved,
                ..
            }
        ));
        assert!(matches!(
            running("M kernel-modules\n7.3.10-0-virt\nM kernel-files\n7.3.11-0-virt\n"),
            RebootNeed::Needed {
                reason: RebootReason::NewerKernel { .. },
                ..
            }
        ));
    }

    /// Без признаков ответа нет, а «не нужна» говорит только сам сервер. Файлы
    /// ядра внутри контейнера ничего не значат.
    #[test]
    fn silence_is_not_a_no() {
        let running = "7.0.14-linuxkit".to_string();
        let quiet = "M kernel-running\n7.0.14-linuxkit\n";
        for rest in [
            "M kernel-modules\nM kernel-files\n",
            "M kernel-shared\nM kernel-modules\n6.1.0-59-arm64\nM kernel-files\n6.1.0-59-arm64\n",
            "M reboot-tool\n124\n",
        ] {
            assert_eq!(
                judged(&format!("{quiet}{rest}")),
                RebootNeed::Unknown {
                    running: running.clone()
                },
                "{rest}"
            );
        }
        assert_eq!(
            judged(&format!("{quiet}M reboot-tool\n0\n")),
            RebootNeed::NotNeeded {
                running: running.clone()
            }
        );
        assert!(matches!(
            judged(&format!("{quiet}M reboot-tool\n1\n")),
            RebootNeed::Needed {
                reason: RebootReason::Tool,
                ..
            }
        ));
    }
}
