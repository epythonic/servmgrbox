//! Список служб systemd: чтение по уже взятому соединению и разбор. Этим
//! пользуются раздел «Службы» и опись сервера.

use crate::models::{ActiveState, Autostart, LoadState, ServiceList, ServiceUnit};
use crate::script_output::{new_mark, sections};
use crate::ssh::SshClient;
use crate::AppError;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Предел вывода скрипта списка.
const SERVICE_LIST_LIMIT_BYTES: usize = 4 * 1024 * 1024;
/// Функция `access_unit`: её текст стоит перед скриптами служб.
pub(crate) const ACCESS_SCRIPT: &str = include_str!("scripts/service_access.sh");
/// Скрипт, который читает все службы, состояния их файлов и службу доступа.
const UNITS_SCRIPT: &str = include_str!("scripts/service_units.sh");
/// Сколько служб уходит в интерфейс; сверх этого список помечен неполным.
const UNIT_LIMIT: usize = 5000;
/// Службы, которые считаются службой доступа, когда сервер не дал понять,
/// через какую пришло соединение.
const FALLBACK_ACCESS_UNITS: [&str; 2] = ["ssh.service", "sshd.service"];

/// Читает службы сервера. Ничего не меняет и root не требует; `None` — на сервере
/// нет systemd. `keep` — экземпляры шаблонов, которые показать, даже если systemd
/// их выгрузил; имена уже проверены. `patience` — сколько ждать вывода.
pub(crate) fn read(
    client: &mut SshClient,
    keep: &[String],
    patience: Duration,
) -> Result<Option<ServiceList>, AppError> {
    let mark = new_mark();
    let mut arguments = vec![mark.as_str()];
    arguments.extend(keep.iter().map(String::as_str));
    let output = client.exec_posix_script_bounded_with_timeout(
        &format!("{ACCESS_SCRIPT}\n{UNITS_SCRIPT}"),
        &arguments,
        SERVICE_LIST_LIMIT_BYTES,
        patience,
    )?;
    let list = parse_list(&output, &mark);
    // Начало без конца — оборванный список, а не короткий.
    if list.is_some() && !sections(&output, &mark).contains_key("end") {
        return Err("The server returned an incomplete list of services".into());
    }
    Ok(list)
}

/// Состояние загрузки по слову systemd.
pub(crate) fn load_state(word: &str) -> LoadState {
    match word {
        "loaded" => LoadState::Loaded,
        "not-found" => LoadState::NotFound,
        "masked" => LoadState::Masked,
        "error" | "bad-setting" => LoadState::Error,
        _ => LoadState::Other,
    }
}

/// Активность по слову systemd.
pub(crate) fn active_state(word: &str) -> ActiveState {
    match word {
        "active" => ActiveState::Active,
        "inactive" => ActiveState::Inactive,
        "failed" => ActiveState::Failed,
        "activating" => ActiveState::Activating,
        "deactivating" => ActiveState::Deactivating,
        "reloading" | "refreshing" => ActiveState::Reloading,
        _ => ActiveState::Other,
    }
}

/// Автозапуск по состоянию файла юнита. Незнакомое слово остаётся вторым
/// значением, чтобы интерфейс показал его как есть; пустое — «не сообщено».
pub(crate) fn autostart(word: &str) -> (Option<Autostart>, Option<String>) {
    let known = match word {
        "" => return (None, None),
        "enabled" => Autostart::Enabled,
        "disabled" => Autostart::Disabled,
        "static" | "indirect" | "generated" | "transient" | "alias" => Autostart::Unmanaged,
        // Файл лежит в другом месте и подключён ссылкой, но сама служба не
        // включена.
        "linked" | "linked-runtime" => Autostart::Disabled,
        "masked" | "masked-runtime" => Autostart::Masked,
        "enabled-runtime" => Autostart::Runtime,
        _ => return (Some(Autostart::Other), Some(word.to_string())),
    };
    (Some(known), None)
}

/// Файл шаблона для экземпляра: `getty@tty1.service` → `getty@.service`.
fn template_of(name: &str) -> Option<String> {
    let (prefix, instance) = name.split_once('@')?;
    let suffix = &instance[instance.rfind('.')?..];
    (instance != suffix).then(|| format!("{prefix}@{suffix}"))
}

/// Через эту ли службу пришло соединение. Когда sshd запускается через сокет,
/// у каждого соединения свой экземпляр (`sshd@….service`), а у приложения
/// соединений два: службой доступа считается любой экземпляр того же шаблона.
/// Когда сервер службу не назвал, защищены службы с обычными именами SSH.
pub(crate) fn guards_access(name: &str, access: Option<&str>) -> bool {
    match access {
        Some(access) => {
            name == access || template_of(name).is_some_and(|own| template_of(access) == Some(own))
        }
        None => FALLBACK_ACCESS_UNITS.contains(&name),
    }
}

/// Имя службы доступа из части `access`.
pub(crate) fn access_of<'a>(parts: &HashMap<&'a str, Vec<&'a str>>) -> Option<&'a str> {
    let name = parts.get("access")?.first()?.trim();
    (!name.is_empty()).then_some(name)
}

/// Разбирает вывод `service_units.sh`. `None` — вывода нет: на сервере нет
/// systemd.
fn parse_list(output: &str, mark: &str) -> Option<ServiceList> {
    let parts = sections(output, mark);
    let lines = parts.get("units")?;
    let files = parts
        .get("files")
        .map(|lines| {
            lines
                .iter()
                .filter_map(|line| line.split_once('\t'))
                .collect::<HashMap<_, _>>()
        })
        .unwrap_or_default();
    let access = access_of(&parts);
    let mut known = HashSet::new();
    let mut units = lines
        .iter()
        .chain(parts.get("idle").into_iter().flatten())
        .filter_map(|line| {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            let [name, load, active, sub, description @ ..] = fields.as_slice() else {
                return None;
            };
            let state = files.get(name).copied().unwrap_or_default();
            let (autostart, autostart_raw) = autostart(state);
            Some(ServiceUnit {
                name: name.to_string(),
                description: (!description.is_empty()).then(|| description.join(" ")),
                load: load_state(load),
                active: active_state(active),
                sub: sub.to_string(),
                autostart,
                autostart_raw,
                guards_access: guards_access(name, access),
            })
        })
        // Файл службы может быть ссылкой: тогда её имя приходит дважды.
        .filter(|unit| known.insert(unit.name.clone()))
        .collect::<Vec<_>>();
    units.sort_by_cached_key(|unit| (unit.active != ActiveState::Failed, unit.name.to_lowercase()));
    let truncated = units.len() > UNIT_LIMIT;
    units.truncate(UNIT_LIMIT);
    Some(ServiceList { units, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Вывод `service_units.sh` на systemd 252.
    const LISTING: &str = "MARK units\n\
        zz-failed.service loaded failed failed Test service that fails\n\
        ssh.service          loaded active running OpenBSD Secure Shell server\n\
        getty@tty1.service loaded active running Getty on tty1\n\
        empty.service loaded inactive dead\n\
        odd.service stub maintenance weird Odd one\n\
        hidden.service masked inactive dead hidden.service\n\
        MARK files\n\
        zz-failed.service\tenabled\n\
        ssh.service\tenabled\n\
        getty@.service\tindirect\n\
        getty@tty1.service\tenabled\n\
        empty.service\tenabled-runtime\n\
        odd.service\tbrand-new-state\n\
        hidden.service\tmasked\n\
        MARK access\n\
        ssh.service\n\
        MARK end\n";

    /// Служба списка по имени.
    fn unit<'a>(list: &'a ServiceList, name: &str) -> &'a ServiceUnit {
        list.units.iter().find(|unit| unit.name == name).unwrap()
    }

    /// собственный, а не шаблона, незнакомое слово остаётся словом.
    #[test]
    fn the_listing_is_read_into_typed_states() {
        let list = parse_list(LISTING, "MARK").unwrap();
        assert!(!list.truncated);
        assert_eq!(list.units[0].name, "zz-failed.service");
        let failed = unit(&list, "zz-failed.service");
        assert_eq!(
            (failed.load, failed.active, failed.sub.as_str()),
            (LoadState::Loaded, ActiveState::Failed, "failed")
        );
        assert_eq!(failed.autostart, Some(Autostart::Enabled));
        assert_eq!(
            failed.description.as_deref(),
            Some("Test service that fails")
        );
        assert_eq!(
            unit(&list, "getty@tty1.service").autostart,
            Some(Autostart::Enabled)
        );
        let empty = unit(&list, "empty.service");
        assert_eq!(
            (empty.description.as_deref(), empty.autostart),
            (None, Some(Autostart::Runtime))
        );
        let odd = unit(&list, "odd.service");
        assert_eq!(
            (odd.load, odd.active),
            (LoadState::Other, ActiveState::Other)
        );
        assert_eq!(
            (odd.autostart, odd.autostart_raw.as_deref()),
            (Some(Autostart::Other), Some("brand-new-state"))
        );
        let hidden = unit(&list, "hidden.service");
        assert_eq!(
            (hidden.load, hidden.autostart),
            (LoadState::Masked, Some(Autostart::Masked))
        );
        let guarded = list.units.iter().filter(|unit| unit.guards_access);
        assert_eq!(
            guarded.map(|unit| unit.name.as_str()).collect::<Vec<_>>(),
            ["ssh.service"]
        );
    }

    /// служба доступа не названа — защищены обычные имена SSH.
    #[test]
    fn missing_parts_are_not_guessed() {
        assert!(parse_list("", "MARK").is_none());
        let list = parse_list("MARK units\nsshd.service loaded active running SSH\nweb.service loaded active running Web\nMARK access\n\nMARK end\n", "MARK").unwrap();
        assert_eq!(unit(&list, "web.service").autostart, None);
        assert!(unit(&list, "sshd.service").guards_access);
        assert!(!unit(&list, "web.service").guards_access);
        // Соединение пришло через другую службу: обычное имя не защищено.
        let other = parse_list("MARK units\nsshd.service loaded active running SSH\nMARK access\nsshd@7.service\nMARK end\n", "MARK").unwrap();
        assert!(!unit(&other, "sshd.service").guards_access);
    }

    /// отброшен.
    #[test]
    fn installed_services_are_listed_beside_the_loaded_ones() {
        let output = "M units\nzeta.service loaded failed failed Z\nBeta.service loaded active running B\nweb.service loaded active running Web\nM idle\nalpha.service loaded inactive dead Runs at night\nweb.service loaded active running Web\ngone.service masked inactive dead\nM files\nalpha.service\tdisabled\nM access\nM end\n";
        let list = parse_list(output, "M").unwrap();
        let names = list.units.iter().map(|unit| unit.name.as_str());
        assert_eq!(
            names.collect::<Vec<_>>(),
            [
                "zeta.service",
                "alpha.service",
                "Beta.service",
                "gone.service",
                "web.service"
            ]
        );
        let alpha = unit(&list, "alpha.service");
        assert_eq!(
            (alpha.active, alpha.autostart, alpha.description.as_deref()),
            (
                ActiveState::Inactive,
                Some(Autostart::Disabled),
                Some("Runs at night")
            )
        );
    }

    /// Текст сервера не может начать часть: метку он не знает.
    #[test]
    fn the_text_of_the_server_cannot_start_a_part() {
        let output = "REAL units\nweb.service loaded active running MARK files\nMARK access\nevil.service\nREAL files\nweb.service\tdisabled\nREAL access\nREAL end\n";
        let list = parse_list(output, "REAL").unwrap();
        assert_eq!(list.units.len(), 1);
        assert_eq!(
            unit(&list, "web.service").autostart,
            Some(Autostart::Disabled)
        );
        assert!(!unit(&list, "web.service").guards_access);
    }

    /// Список сверх предела обрезан и помечен.
    #[test]
    fn a_list_over_the_limit_says_so() {
        let mut output = String::from("M units\n");
        for index in 0..=UNIT_LIMIT {
            output.push_str(&format!("u{index}.service loaded inactive dead\n"));
        }
        let list = parse_list(&output, "M").unwrap();
        assert_eq!((list.units.len(), list.truncated), (UNIT_LIMIT, true));
    }

    /// Шаблон есть только у экземпляра.
    #[test]
    fn only_an_instance_has_a_template() {
        assert_eq!(
            template_of("getty@tty1.service").as_deref(),
            Some("getty@.service")
        );
        assert_eq!(template_of("getty@.service"), None);
        assert_eq!(template_of("ssh.service"), None);
    }
}
