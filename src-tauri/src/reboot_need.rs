//! Нужна ли серверу перезагрузка и почему; общее для «Пакетов» и «Обслуживания».
//!
//! Отметку о перезагрузке ставят не все: на чистом Debian её не создаёт ни одна
//! программа. Поэтому «не нужна» говорится, только если это сказал сам сервер, а
//! без признаков ответ — «неизвестно».

use serde::Serialize;
use std::cmp::Ordering;
use std::collections::HashMap;

/// Нужна ли серверу перезагрузка. `running` — версия работающего ядра; пусто,
/// если сервер её не назвал.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RebootNeed {
    Needed {
        running: String,
        reason: RebootReason,
    },
    /// Так сказал сам сервер.
    NotNeeded { running: String },
    /// Признаков нет, но и узнать наверняка нечем.
    Unknown { running: String },
}

/// Почему серверу нужна перезагрузка.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RebootReason {
    /// Сервер отметил это сам; `packages` — кто попросил, если известно.
    Flag { packages: Vec<String> },
    /// Установлено ядро того же вида новее работающего.
    NewerKernel { installed: String },
    /// Файлов работающего ядра больше нет: на его месте другое.
    KernelRemoved,
    /// Так ответила программа `needs-restarting`.
    Tool,
}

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

/// Метка выпуска дистрибутива в версии ядра: `el9_4`, `fc45`, `arch1`. Она
/// меняется при обновлении системы, а ядро остаётся того же вида.
fn is_release(word: &str) -> bool {
    ["el", "fc", "amzn", "arch"].iter().any(|name| {
        word.strip_prefix(name).is_some_and(|number| {
            !number.is_empty()
                && number
                    .bytes()
                    .all(|sign| sign.is_ascii_digit() || sign == b'_')
        })
    })
}

/// Одного ли вида ядра. Метка выпуска и номер после неё не сравниваются.
fn same_kind(one: &str, other: &str) -> bool {
    kind_words(one).eq(kind_words(other))
}

/// Слова вида ядра без меток выпуска и номеров.
fn kind_words(kind: &str) -> impl Iterator<Item = &str> {
    kind.split(['.', '-'])
        .filter(|word| !is_release(word) && word.parse::<u64>().is_err())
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
        .filter(|((number, other), _)| {
            same_kind(other, kind) && number.cmp(&now) == Ordering::Greater
        })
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
        // Папки ядер другого вида ничего не значат: ядро хостинга стоит вне
        // системы, и своей папки у него нет никогда.
        let modules = lines("kernel-modules");
        let kind = parted(&running).1;
        if !modules.contains(&running.as_str())
            && modules
                .iter()
                .any(|module| same_kind(parted(module).1, kind))
        {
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

    /// Метка выпуска дистрибутива меняется с каждым его обновлением и вида ядра
    /// не меняет. Имена взяты из пакетов Rocky Linux 9.4 и 9.9 и Fedora.
    #[test]
    fn a_new_release_of_the_distribution_is_the_same_kind() {
        for (running, installed) in [
            (
                "5.14.0-427.42.1.el9_4.aarch64",
                "5.14.0-741.38.1.el9_9.aarch64",
            ),
            ("7.2.11-300.fc44.aarch64", "7.3.11-300.fc45.aarch64"),
        ] {
            assert_eq!(newer(running, &[installed]).as_deref(), Some(installed));
        }
        for (running, other) in [
            (
                "5.14.0-427.42.1.el9_4.x86_64",
                "5.14.0-741.38.1.el9_9.x86_64+rt",
            ),
            (
                "5.14.0-427.42.1.el9_4.x86_64",
                "5.15.0-209.161.7.2.el9uek.x86_64",
            ),
        ] {
            assert_eq!(newer(running, &[other]), None, "{other}");
        }
    }

    /// Ядро хостинга стоит вне системы: ядра дистрибутива рядом с ним не значат,
    /// что его заменили.
    #[test]
    fn a_kernel_of_the_host_is_not_a_replaced_one() {
        assert_eq!(
            judged("M kernel-running\n6.6.0-x86_64-linode163\nM kernel-modules\n6.1.0-25-amd64\nM kernel-files\n6.1.0-25-amd64\n"),
            RebootNeed::Unknown {
                running: "6.6.0-x86_64-linode163".to_string()
            }
        );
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
