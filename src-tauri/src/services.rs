//! Раздел «Службы»: службы systemd.

use crate::models::*;
use crate::paging::{page, page_limit};
use crate::ssh::{
    is_control_error, quote_shell, validate_unit_name, with_client, with_long_work_client,
    SshClient, SERVICE_FAILED,
};
use crate::storage::Store;
use crate::sudo::{execute_privileged, execute_privileged_long};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Скрипт, который отбирает службы и делит их на страницы.
const SERVICE_LIST_SCRIPT: &str = include_str!("scripts/service_list.sh");
/// Предел его вывода.
const SERVICE_LIST_LIMIT_BYTES: usize = 4 * 1024 * 1024;

/// Страница служб systemd с признаком автозапуска, упавшие первыми. Без systemd
/// список пуст.
pub fn services(
    store: &Store,
    server_id: &str,
    offset: usize,
    limit: usize,
    operation_id: Option<&str>,
) -> Result<Page<ServiceInfo>, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let limit = page_limit(limit);
        let output = client.exec_posix_script_bounded(
            SERVICE_LIST_SCRIPT,
            &[&offset.to_string(), &limit.to_string()],
            SERVICE_LIST_LIMIT_BYTES,
        )?;
        let mut services = parse_services(&output);
        let visible_count = services.len().min(limit);
        if visible_count > 0 {
            let names = services[..visible_count]
                .iter()
                .map(|service| quote_shell(&service.name))
                .collect::<Vec<_>>()
                .join(" ");
            let states = client
                .exec(&format!(
                    "for unit in {names}; do state=\"$(LC_ALL=C systemctl is-enabled \"$unit\" 2>/dev/null || true)\"; printf '%s\\t%s\\n' \"$unit\" \"$state\"; done"
                ))?
                .stdout
                .lines()
                .filter_map(|line| {
                    let (name, state) = line.split_once('\t')?;
                    (!state.is_empty()).then(|| (name.to_string(), state.to_string()))
                })
                .collect::<std::collections::HashMap<_, _>>();
            for service in services.iter_mut().take(visible_count) {
                service.enabled = states.get(&service.name).map(|state| state == "enabled");
            }
        }
        Ok(page(services, limit))
    })
}

/// Читает строки `systemctl list-units` без знаков состояния.
fn parse_services(output: &str) -> Vec<ServiceInfo> {
    output
        .lines()
        .filter_map(|line| {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            let [name, load_state, active_state, sub_state, description @ ..] = fields.as_slice()
            else {
                return None;
            };
            Some(ServiceInfo {
                name: name.to_string(),
                load_state: load_state.to_string(),
                active_state: active_state.to_string(),
                sub_state: sub_state.to_string(),
                description: description.join(" "),
                enabled: None,
            })
        })
        .collect()
}

/// Свойства службы, последние 60 строк её журнала и путь к файлу.
pub fn service_details(
    store: &Store,
    server_id: &str,
    service: &str,
    operation_id: Option<&str>,
) -> Result<ServiceDetails, String> {
    validate_unit_name(service)?;
    with_client(store, server_id, operation_id, |client, _| {
        let properties = client
            .exec(&format!(
                "systemctl show {} --no-pager 2>/dev/null || true",
                quote_shell(service)
            ))?
            .stdout
            .lines()
            .filter_map(|line| {
                line.split_once('=')
                    .map(|(key, value)| (key.to_string(), value.to_string()))
            })
            .filter(|(key, value)| {
                !value.is_empty()
                    && [
                        "Description",
                        "ActiveState",
                        "SubState",
                        "UnitFileState",
                        "FragmentPath",
                        "MainPID",
                        "ExecStart",
                        "MemoryCurrent",
                        "TasksCurrent",
                    ]
                    .contains(&key.as_str())
            })
            .collect();
        let journal = client
            .exec(&format!(
                "journalctl -u {} -n 60 --no-pager -o short-iso 2>/dev/null || true",
                quote_shell(service)
            ))?
            .stdout;
        let unit_file = client
            .exec(&format!(
                "systemctl show {} -p FragmentPath --value --no-pager 2>/dev/null || true",
                quote_shell(service)
            ))?
            .stdout
            .trim()
            .to_string();
        Ok(ServiceDetails {
            name: service.to_string(),
            properties,
            journal,
            unit_file: (!unit_file.is_empty()).then_some(unit_file),
        })
    })
}

/// Запускает, останавливает, перезапускает службу или меняет её автозапуск от
/// root.
pub fn service_action(
    store: &Store,
    server_id: &str,
    service: &str,
    action: &str,
    operation_id: Option<&str>,
) -> Result<(), String> {
    validate_unit_name(service)?;
    if !["start", "stop", "restart", "reload", "enable", "disable"].contains(&action) {
        return Err("Unsupported service action".to_string());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        execute_privileged(
            client,
            profile,
            store,
            &format!("systemctl {action} {}", quote_shell(service)),
        )
        .map(|_| ())
    })
}

/// Функция `access_unit`: её текст стоит перед обоими скриптами служб.
const ACCESS_SCRIPT: &str = include_str!("scripts/service_access.sh");
/// Скрипт, который читает все службы, состояния их файлов и службу доступа.
const UNITS_SCRIPT: &str = include_str!("scripts/service_units.sh");
/// Скрипт, который читает сведения об одной службе и её журнал.
const DETAILS_SCRIPT: &str = include_str!("scripts/service_details.sh");
/// Предел вывода скрипта сведений: свойства и шестьдесят строк журнала.
const DETAILS_LIMIT_BYTES: usize = 1024 * 1024;
/// Сколько служб уходит в интерфейс; сверх этого список помечен неполным.
const UNIT_LIMIT: usize = 5000;
/// Службы, которые считаются службой доступа, когда сервер не дал понять,
/// через какую пришло соединение.
const FALLBACK_ACCESS_UNITS: [&str; 2] = ["ssh.service", "sshd.service"];

/// Почему действие со службой не выполнено или сведения не прочитаны.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ServiceReason {
    /// Такой службы на сервере нет.
    NotFound,
    /// Служба замаскирована: запустить и включить её нельзя.
    Masked,
    /// systemd действие не выполнил, или служба после него упала.
    Failed,
    /// Остановка или выключение службы, через которую подключено приложение,
    /// без согласия на потерю доступа.
    AccessUnit,
    InvalidName,
    NoSystemd,
}

/// Отказ в действии со службой. Интерфейс называет причину по `reason`, а
/// `detail` показывает рядом без перевода. Причину назначает приложение: по
/// пробе до действия, коду выхода и состоянию после, но не по тексту сервера.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServiceFailure {
    pub reason: ServiceReason,
    /// Имя службы, как его прислал интерфейс.
    pub unit: String,
    /// Сообщение systemd без изменений; пусто, если его нет.
    pub detail: String,
    /// Состояние службы после неудавшегося действия, если его удалось
    /// прочитать: экран показывает его сразу.
    pub profile: Option<Box<ServiceProfile>>,
}

impl ServiceFailure {
    /// Отказ по собственной проверке приложения: текста сервера в нём нет.
    pub(crate) fn new(reason: ServiceReason, unit: &str) -> Self {
        Self {
            reason,
            unit: unit.to_string(),
            detail: String::new(),
            profile: None,
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    /// Имя, подробность и состояние лежат внутри JSON, поэтому их текст не
    /// может ни начать другую пометку, ни сменить причину.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк и чисел всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{SERVICE_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(SERVICE_FAILED)?).ok()
    }
}

/// Проверяет имя службы до обращения к серверу: имя юнита systemd с
/// окончанием `.service`.
fn check_service_name(service: &str) -> Result<(), String> {
    if validate_unit_name(service).is_err() || !service.ends_with(".service") {
        return Err(ServiceFailure::new(ServiceReason::InvalidName, service).into_error());
    }
    Ok(())
}

/// Слово для строк, делящих вывод скрипта на части. Случайное, чтобы текст
/// systemd (описание службы, строка журнала) не мог подделать начало части.
fn new_mark() -> String {
    format!("m{}", uuid::Uuid::new_v4().simple())
}

/// Делит вывод скрипта на части по строкам «метка, пробел, имя части».
fn sections<'a>(output: &'a str, mark: &str) -> HashMap<&'a str, Vec<&'a str>> {
    let mut parts: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut current = None;
    for line in output.lines() {
        match line
            .strip_prefix(mark)
            .and_then(|rest| rest.strip_prefix(' '))
        {
            Some(name) => {
                parts.entry(name).or_default();
                current = Some(name);
            }
            None => {
                if let Some(lines) = current.and_then(|name| parts.get_mut(name)) {
                    lines.push(line);
                }
            }
        }
    }
    parts
}

/// Состояние загрузки по слову systemd.
fn load_state(word: &str) -> LoadState {
    match word {
        "loaded" => LoadState::Loaded,
        "not-found" => LoadState::NotFound,
        "masked" => LoadState::Masked,
        "error" | "bad-setting" => LoadState::Error,
        _ => LoadState::Other,
    }
}

/// Активность по слову systemd.
fn active_state(word: &str) -> ActiveState {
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
fn autostart(word: &str) -> (Option<Autostart>, Option<String>) {
    let known = match word {
        "" => return (None, None),
        "enabled" => Autostart::Enabled,
        "disabled" => Autostart::Disabled,
        "static" | "indirect" | "generated" | "transient" | "alias" | "linked" => {
            Autostart::Unmanaged
        }
        "masked" | "masked-runtime" => Autostart::Masked,
        "enabled-runtime" | "linked-runtime" => Autostart::Runtime,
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

/// Через эту ли службу пришло соединение. Когда сервер службу не назвал,
/// защищены службы с обычными именами SSH.
fn guards_access(name: &str, access: Option<&str>) -> bool {
    match access {
        Some(access) => name == access,
        None => FALLBACK_ACCESS_UNITS.contains(&name),
    }
}

/// Имя службы доступа из части `access`.
fn access_of<'a>(parts: &HashMap<&'a str, Vec<&'a str>>) -> Option<&'a str> {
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
    let mut units = lines
        .iter()
        .filter_map(|line| {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            let [name, load, active, sub, description @ ..] = fields.as_slice() else {
                return None;
            };
            let state = files
                .get(name)
                .copied()
                .or_else(|| files.get(template_of(name)?.as_str()).copied())
                .unwrap_or_default();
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
        .collect::<Vec<_>>();
    let truncated = units.len() > UNIT_LIMIT;
    units.truncate(UNIT_LIMIT);
    Some(ServiceList { units, truncated })
}

/// Число из свойства systemd. «Не задано» systemd пишет словами или
/// наибольшим 64-битным числом.
fn counted(value: Option<&&str>) -> Option<u64> {
    value?
        .parse::<u64>()
        .ok()
        .filter(|number| *number != u64::MAX)
}

/// Время из свойства, спрошенного с `--timestamp=unix`: `@1798051083`. Текст
/// старого systemd и пустое значение — «не сообщено».
fn unix_time(value: Option<&&str>) -> Option<i64> {
    let seconds = value?.strip_prefix('@')?;
    seconds.split('.').next()?.parse().ok()
}

/// Команда запуска из свойства `ExecStart`: то, что стоит в `argv[]`.
fn start_command(value: Option<&&str>) -> Option<String> {
    let (_, rest) = value?.split_once("argv[]=")?;
    let command = rest.split(" ; ").next()?.trim();
    (!command.is_empty()).then(|| command.to_string())
}

/// Разбирает вывод `service_details.sh`. `None` — вывода нет: на сервере нет
/// systemd.
fn parse_profile(output: &str, mark: &str, service: &str) -> Option<ServiceProfile> {
    let parts = sections(output, mark);
    let properties = parts
        .get("properties")?
        .iter()
        .filter_map(|line| line.split_once('='))
        .collect::<HashMap<_, _>>();
    let text = |key: &str| {
        properties
            .get(key)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
    };
    let active = active_state(text("ActiveState").unwrap_or_default());
    let (autostart, autostart_raw) = autostart(text("UnitFileState").unwrap_or_default());
    let since = match active {
        ActiveState::Active | ActiveState::Reloading => properties.get("ActiveEnterTimestamp"),
        _ => properties.get("InactiveEnterTimestamp"),
    };
    Some(ServiceProfile {
        unit: ServiceUnit {
            name: service.to_string(),
            description: text("Description").map(str::to_string),
            load: load_state(text("LoadState").unwrap_or_default()),
            active,
            sub: text("SubState").unwrap_or_default().to_string(),
            autostart,
            autostart_raw,
            guards_access: guards_access(service, access_of(&parts)),
        },
        since: unix_time(since),
        main_pid: counted(properties.get("MainPID"))
            .filter(|pid| *pid != 0)
            .and_then(|pid| u32::try_from(pid).ok()),
        memory_bytes: counted(properties.get("MemoryCurrent")),
        tasks: counted(properties.get("TasksCurrent")),
        command: start_command(properties.get("ExecStart")),
        unit_file: text("FragmentPath").map(str::to_string),
        result: text("Result").map(str::to_string),
        exit_status: text("ExecMainStatus").and_then(|value| value.parse().ok()),
        can_reload: text("CanReload") == Some("yes"),
        journal: parts.get("journal").map(|lines| {
            lines
                .iter()
                // Строки вида «-- No entries --» пишет сам journalctl.
                .filter(|line| !line.starts_with("-- ") && !line.trim().is_empty())
                .map(|line| line.to_string())
                .collect()
        }),
    })
}

/// Все службы сервера с состоянием автозапуска, упавшие первыми. Ничего не
/// меняет и root не требует. На сервере без systemd — отказ `NoSystemd`.
pub fn list_services(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ServiceList, String> {
    with_client(store, server_id, operation_id, |client, _| {
        let mark = new_mark();
        let output = client.exec_posix_script_bounded(
            &format!("{ACCESS_SCRIPT}\n{UNITS_SCRIPT}"),
            &[&mark],
            SERVICE_LIST_LIMIT_BYTES,
        )?;
        parse_list(&output, &mark)
            .ok_or_else(|| ServiceFailure::new(ServiceReason::NoSystemd, "").into_error())
    })
}

/// Читает сведения о службе на уже взятом соединении. Службы, которой нет, —
/// отказ `NotFound`.
fn profile_on(client: &mut SshClient, service: &str) -> Result<ServiceProfile, String> {
    let mark = new_mark();
    let output = client.exec_posix_script_bounded(
        &format!("{ACCESS_SCRIPT}\n{DETAILS_SCRIPT}"),
        &[&mark, service],
        DETAILS_LIMIT_BYTES,
    )?;
    let profile = parse_profile(&output, &mark, service)
        .ok_or_else(|| ServiceFailure::new(ServiceReason::NoSystemd, service).into_error())?;
    if profile.unit.load == LoadState::NotFound {
        return Err(ServiceFailure::new(ServiceReason::NotFound, service).into_error());
    }
    Ok(profile)
}

/// Сведения о службе и последние строки её журнала. Ничего не меняет и root
/// не требует: журнал, который пользователю соединения читать нельзя, придёт
/// пустым.
pub fn read_service(
    store: &Store,
    server_id: &str,
    service: &str,
    operation_id: Option<&str>,
) -> Result<ServiceProfile, String> {
    check_service_name(service)?;
    with_client(store, server_id, operation_id, |client, _| {
        profile_on(client, service)
    })
}

/// Слово systemctl для действия.
fn verb(action: ServiceAction) -> &'static str {
    match action {
        ServiceAction::Start => "start",
        ServiceAction::Stop => "stop",
        ServiceAction::Restart => "restart",
        ServiceAction::Reload => "reload",
        ServiceAction::Enable => "enable",
        ServiceAction::Disable => "disable",
    }
}

/// Отказ, который виден по состоянию службы до действия; `None` — действие
/// можно выполнять. Проверка ничего не меняет на сервере.
fn refusal(
    before: &ServiceProfile,
    action: ServiceAction,
    access_loss_accepted: bool,
) -> Option<ServiceReason> {
    let masked =
        before.unit.load == LoadState::Masked || before.unit.autostart == Some(Autostart::Masked);
    let wakes = matches!(
        action,
        ServiceAction::Start | ServiceAction::Restart | ServiceAction::Enable
    );
    let cuts_access = matches!(action, ServiceAction::Stop | ServiceAction::Disable);
    if masked && wakes {
        Some(ServiceReason::Masked)
    } else if cuts_access && before.unit.guards_access && !access_loss_accepted {
        Some(ServiceReason::AccessUnit)
    } else {
        None
    }
}

/// Выполняет действие со службой от root, один раз, и возвращает её
/// состояние после него.
///
/// До действия проба выясняет, что служба есть, не замаскирована и что это не
/// служба доступа без согласия `access_loss_accepted`. Идёт по соединению для
/// долгой работы и ждёт службу, которая останавливается дольше обычного срока
/// команды. Успех — systemctl ответил нулём, и служба после этого не упала;
/// иначе отказ `Failed` с сообщением systemctl и прочитанным состоянием.
/// Прерванное действие могло выполниться: systemd доводит начатое до конца.
pub fn run_service_action(
    store: &Store,
    server_id: &str,
    service: &str,
    action: ServiceAction,
    access_loss_accepted: bool,
    operation_id: Option<&str>,
) -> Result<ServiceProfile, String> {
    check_service_name(service)?;
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let before = profile_on(client, service)?;
        if let Some(reason) = refusal(&before, action, access_loss_accepted) {
            return Err(ServiceFailure::new(reason, service).into_error());
        }
        client.check_cancelled()?;
        let command = format!("systemctl {} -- {}", verb(action), quote_shell(service));
        let ran = execute_privileged_long(client, profile, store, &command);
        match ran {
            // Вопрос о пароле и отмена идут дальше как есть: на них отвечают
            // ворота вопросов и очередь операций.
            Err(error) if is_control_error(&error) => Err(error),
            ran => {
                let after = profile_on(client, service);
                let failed = |detail: String, after: Option<ServiceProfile>| ServiceFailure {
                    reason: ServiceReason::Failed,
                    unit: service.to_string(),
                    detail,
                    profile: after.map(Box::new),
                };
                match (ran, after) {
                    (Ok(_), Ok(after)) if after.unit.active != ActiveState::Failed => Ok(after),
                    (Ok(_), Ok(after)) => Err(failed(String::new(), Some(after)).into_error()),
                    // Действие выполнено, а состояние прочитать не удалось:
                    // это ошибка чтения, а не действия.
                    (Ok(_), Err(error)) => Err(error),
                    (Err(error), after) => Err(failed(error, after.ok()).into_error()),
                }
            }
        }
    })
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
        getty@.service\tstatic\n\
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

    /// Состояния приходят перечислениями, автозапуск экземпляра берётся у
    /// шаблона, незнакомое слово остаётся словом.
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
            Some(Autostart::Unmanaged)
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

    /// Нет вывода — нет systemd; нет части о файлах — автозапуск не сообщён;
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

    /// Сведения работающей службы на systemd 252.
    #[test]
    fn a_running_service_is_described() {
        let output = "M properties\nMainPID=7894\nResult=success\nExecMainStatus=0\nMemoryCurrent=36265984\nTasksCurrent=1\nId=zz-running.service\nDescription=Test service = that runs\nLoadState=loaded\nActiveState=active\nSubState=running\nFragmentPath=/etc/systemd/system/zz-running.service\nUnitFileState=enabled\nActiveEnterTimestamp=@1798051083\nInactiveEnterTimestamp=@1798000000\nCanReload=yes\nExecStart={ path=/bin/sleep ; argv[]=/bin/sleep infinity ; ignore_errors=no ; start_time=[n/a] ; pid=7894 ; code=(null) ; status=0/0 }\nM journal\n2026-12-24T07:39:03+0000 host systemd[1]: Started zz-running.service.\nM properties\n\nM access\nssh.service\nM end\n";
        let profile = parse_profile(output, "M", "zz-running.service").unwrap();
        assert_eq!(
            profile.unit.description.as_deref(),
            Some("Test service = that runs")
        );
        assert_eq!(
            (
                profile.unit.active,
                profile.unit.autostart,
                profile.unit.guards_access
            ),
            (ActiveState::Active, Some(Autostart::Enabled), false)
        );
        assert_eq!(profile.since, Some(1_798_051_083));
        assert_eq!(
            (profile.main_pid, profile.memory_bytes, profile.tasks),
            (Some(7894), Some(36_265_984), Some(1))
        );
        assert_eq!(profile.command.as_deref(), Some("/bin/sleep infinity"));
        assert_eq!(
            profile.unit_file.as_deref(),
            Some("/etc/systemd/system/zz-running.service")
        );
        assert_eq!(
            (profile.result.as_deref(), profile.exit_status),
            (Some("success"), Some(0))
        );
        assert!(profile.can_reload);
        assert_eq!(profile.journal.unwrap().len(), 1);
    }

    /// У остановленной службы нет процесса и памяти; старый systemd отдаёт
    /// время текстом, и оно не угадывается; без journalctl журнала нет.
    #[test]
    fn what_was_not_reported_is_absent() {
        let output = "M properties\nMainPID=0\nResult=exit-code\nExecMainStatus=1\nMemoryCurrent=[not set]\nTasksCurrent=18446744073709551615\nDescription=\nLoadState=loaded\nActiveState=failed\nSubState=failed\nUnitFileState=\nActiveEnterTimestamp=\nInactiveEnterTimestamp=Wed 2026-12-23 18:38:03 UTC\nCanReload=no\nM access\nM end\n";
        let profile = parse_profile(output, "M", "sshd.service").unwrap();
        assert_eq!(
            (
                profile.main_pid,
                profile.memory_bytes,
                profile.tasks,
                profile.since
            ),
            (None, None, None, None)
        );
        assert_eq!(
            (profile.unit.description, profile.unit.autostart),
            (None, None)
        );
        assert_eq!(
            (profile.result.as_deref(), profile.exit_status),
            (Some("exit-code"), Some(1))
        );
        assert_eq!(
            (profile.command, profile.unit_file, profile.journal),
            (None, None, None)
        );
        assert!(!profile.can_reload);
        assert!(profile.unit.guards_access);
        assert!(parse_profile("", "M", "a.service").is_none());
        let quiet = parse_profile(
            "M properties\nActiveState=inactive\nM journal\n-- No entries --\nM end\n",
            "M",
            "a.service",
        )
        .unwrap();
        assert_eq!(quiet.journal, Some(Vec::new()));
    }

    /// Что можно понять до действия, выясняется до действия.
    #[test]
    fn a_refusal_is_known_before_the_action() {
        let profile = |load, autostart, guards_access| {
            let mut profile = parse_profile(
                "M properties\nActiveState=active\nM end\n",
                "M",
                "a.service",
            )
            .unwrap();
            profile.unit.load = load;
            profile.unit.autostart = autostart;
            profile.unit.guards_access = guards_access;
            profile
        };
        let plain = profile(LoadState::Loaded, Some(Autostart::Enabled), false);
        let masked = profile(LoadState::Masked, Some(Autostart::Masked), false);
        let access = profile(LoadState::Loaded, Some(Autostart::Enabled), true);
        use ServiceAction::*;
        for action in [Start, Stop, Restart, Reload, Enable, Disable] {
            assert_eq!(refusal(&plain, action, false), None, "{action:?}");
        }
        for action in [Start, Restart, Enable] {
            assert_eq!(
                refusal(&masked, action, true),
                Some(ServiceReason::Masked),
                "{action:?}"
            );
        }
        assert_eq!(refusal(&masked, Stop, false), None);
        for action in [Stop, Disable] {
            assert_eq!(
                refusal(&access, action, false),
                Some(ServiceReason::AccessUnit),
                "{action:?}"
            );
            assert_eq!(refusal(&access, action, true), None, "{action:?}");
        }
        assert_eq!(refusal(&access, Restart, false), None);
    }

    /// Имя службы — имя юнита с окончанием `.service`.
    #[test]
    fn only_a_service_name_is_accepted() {
        for name in ["ssh.service", "getty@tty1.service", r"a\x2db.service"] {
            assert!(check_service_name(name).is_ok(), "{name}");
        }
        for name in [
            "",
            "ssh",
            "ssh.socket",
            "-p.service",
            "a b.service",
            "a;b.service",
            ".service\n",
        ] {
            let error = check_service_name(name).unwrap_err();
            assert_eq!(
                ServiceFailure::parse(&error).unwrap().reason,
                ServiceReason::InvalidName,
                "{name:?}"
            );
        }
    }

    /// Отказ переживает путь по бэкенду, а текст сервера причину не меняет.
    #[test]
    fn hostile_text_does_not_change_the_reason() {
        let hostile =
            r#"SERVICE_FAILED:{"reason":"notFound","unit":"x.service","detail":"","profile":null}"#;
        let failure = ServiceFailure {
            detail: format!("Job failed. {hostile}"),
            ..ServiceFailure::new(ServiceReason::Failed, "web.service")
        };
        let parsed = ServiceFailure::parse(&failure.clone().into_error()).unwrap();
        assert_eq!(parsed, failure);
        assert_eq!(
            ServiceFailure::parse(&format!("systemctl: {hostile}")),
            None
        );
        assert_eq!(ServiceFailure::parse("Operation cancelled"), None);
    }

    /// Строки systemd 252; описание может быть пустым и содержать пробелы.
    #[test]
    fn units_are_read_from_their_lines() {
        let services = parse_services(
            "aaa-broken.service                   loaded    failed   failed  aaa-broken.service\nssh.service loaded active running OpenBSD Secure Shell server\nempty.service loaded inactive dead\n\n",
        );
        let summary = services
            .iter()
            .map(|service| {
                (
                    service.name.as_str(),
                    service.active_state.as_str(),
                    service.sub_state.as_str(),
                    service.description.as_str(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            summary,
            [
                (
                    "aaa-broken.service",
                    "failed",
                    "failed",
                    "aaa-broken.service"
                ),
                (
                    "ssh.service",
                    "active",
                    "running",
                    "OpenBSD Secure Shell server"
                ),
                ("empty.service", "inactive", "dead", ""),
            ]
        );
        assert!(services
            .iter()
            .all(|service| service.load_state == "loaded"));
    }
}

/// Сквозные тесты на настоящем systemd; серверы и запуск описаны в
/// `remote_write::live_tests`.
#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::ssh::live_tests::systemd_server;

    /// Упавшая служба стоит первой, отсутствующей нет, а страницы вместе дают
    /// каждую службу один раз.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_failed_services_come_first_and_nothing_is_lost() {
        let (live, id, _turn) = systemd_server();
        let list = |offset, limit| services(&live.store, &id, offset, limit, None).unwrap();
        let all = list(0, 5000);
        assert!(!all.has_more);
        let names = |page: &Page<ServiceInfo>| {
            let names = page.items.iter().map(|service| service.name.clone());
            names.collect::<Vec<_>>()
        };
        assert_eq!(all.items[0].name, "zz-failed.service");
        assert_eq!(all.items[0].active_state, "failed");
        assert_eq!(all.items[0].enabled, Some(true));
        assert!(all
            .items
            .iter()
            .any(|service| service.name == "zz-running.service"
                && service.active_state == "active"
                && service.description == "Test service that runs"));
        assert!(!names(&all).contains(&"zz-missing.service".to_string()));
        assert!(all
            .items
            .iter()
            .all(|service| service.load_state != "not-found"));
        let mut pages = Vec::new();
        loop {
            let page = list(pages.len(), 7);
            pages.extend(names(&page));
            if !page.has_more {
                break;
            }
            assert_eq!(page.items.len(), 7);
        }
        assert_eq!(pages, names(&all));
    }

    /// Соединение с сервером systemd для приготовлений и проверок теста.
    fn shell() -> SshClient {
        SshClient::connect_for_tests("127.0.0.1:2225", "root", "servmgrbox123").unwrap()
    }

    /// Причина отказа из ошибки с пометкой.
    fn reason<T: std::fmt::Debug>(result: Result<T, String>) -> ServiceFailure {
        let error = result.unwrap_err();
        ServiceFailure::parse(&error).unwrap_or_else(|| panic!("no reason in {error}"))
    }

    /// Временные службы теста: убираются и после упавшего теста.
    struct Scratch(&'static [&'static str]);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let mut client = shell();
            for name in self.0 {
                let _ = client.exec(&format!(
                    "systemctl kill -s KILL {name} 2>/dev/null; systemctl unmask {name} 2>/dev/null; systemctl disable {name} 2>/dev/null; rm -f /etc/systemd/system/{name} /run/systemd/system/{name}; systemctl reset-failed {name} 2>/dev/null"
                ));
            }
            let _ = client.exec("systemctl daemon-reload");
        }
    }

    /// Весь список одним запросом: упавшая первой, автозапуск назван точно,
    /// служба доступа — та, через которую пришло соединение.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_list_has_every_service_with_its_autostart() {
        let (live, id, _turn) = systemd_server();
        let list = list_services(&live.store, &id, None).unwrap();
        assert!(!list.truncated);
        let unit = |name: &str| list.units.iter().find(|unit| unit.name == name);
        assert_eq!(list.units[0].name, "zz-failed.service");
        assert_eq!(list.units[0].active, ActiveState::Failed);
        assert_eq!(list.units[0].autostart, Some(Autostart::Enabled));
        let running = unit("zz-running.service").unwrap();
        assert_eq!(running.active, ActiveState::Active);
        assert_eq!(
            running.description.as_deref(),
            Some("Test service that runs")
        );
        assert!(unit("zz-missing.service").is_none());
        assert!(list
            .units
            .iter()
            .all(|unit| unit.load != LoadState::NotFound));
        // Служба без раздела установки не названа выключенной.
        assert_eq!(
            unit("systemd-journald.service").unwrap().autostart,
            Some(Autostart::Unmanaged)
        );
        let guarded = list.units.iter().filter(|unit| unit.guards_access);
        assert_eq!(
            guarded.map(|unit| unit.name.as_str()).collect::<Vec<_>>(),
            ["ssh.service"]
        );
        let mut names = list
            .units
            .iter()
            .map(|unit| unit.name.as_str())
            .collect::<Vec<_>>();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "a service is listed twice");
        // На сервере без systemd это названо причиной, а не пустым списком.
        let alpine = live.trusted_server(2221).id;
        assert_eq!(
            reason(list_services(&live.store, &alpine, None)).reason,
            ServiceReason::NoSystemd
        );
    }

    /// Сведения: что есть у работающей службы и чего нет у упавшей.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_service_is_described_by_what_the_server_reports() {
        let (live, id, _turn) = systemd_server();
        let read = |name: &str| read_service(&live.store, &id, name, None);
        let act = |action| {
            run_service_action(&live.store, &id, "zz-running.service", action, false, None)
        };
        let restarted = act(ServiceAction::Restart).unwrap();
        let running = read("zz-running.service").unwrap();
        assert_eq!(restarted.main_pid, running.main_pid);
        assert_eq!(running.unit.active, ActiveState::Active);
        assert_eq!(running.unit.sub, "running");
        assert!(running.main_pid.is_some());
        assert!(running.since.is_some_and(|since| since > 1_700_000_000));
        assert_eq!(running.command.as_deref(), Some("/bin/sleep infinity"));
        assert_eq!(
            running.unit_file.as_deref(),
            Some("/etc/systemd/system/zz-running.service")
        );
        assert!(running.can_reload);
        let journal = running.journal.unwrap();
        assert!(
            journal
                .iter()
                .any(|line| line.contains("Started zz-running.service")),
            "{journal:?}"
        );
        assert!(journal.len() <= 60);

        let failed = read("zz-failed.service").unwrap();
        assert_eq!(failed.unit.active, ActiveState::Failed);
        assert_eq!((failed.main_pid, failed.memory_bytes), (None, None));
        assert_eq!(
            (failed.result.as_deref(), failed.exit_status),
            (Some("exit-code"), Some(1))
        );
        assert!(!failed.can_reload);

        assert_eq!(
            reason(read("zz-nope.service")).reason,
            ServiceReason::NotFound
        );
        assert_eq!(
            reason(read("-p.service")).reason,
            ServiceReason::InvalidName
        );
        assert!(read("ssh.service").unwrap().unit.guards_access);
    }

    /// Действия возвращают состояние после себя; запуск, который systemd не
    /// выполнил, — отказ с этим состоянием и его сообщением.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_an_action_reports_the_state_it_left() {
        let (live, id, _turn) = systemd_server();
        let act =
            |name: &str, action| run_service_action(&live.store, &id, name, action, false, None);
        let unit = "zz-running.service";
        let stopped = act(unit, ServiceAction::Stop).unwrap();
        assert_eq!(
            (stopped.unit.active, stopped.main_pid),
            (ActiveState::Inactive, None)
        );
        let started = act(unit, ServiceAction::Start).unwrap();
        assert_eq!(started.unit.active, ActiveState::Active);
        let restarted = act(unit, ServiceAction::Restart).unwrap();
        assert!(restarted.main_pid.is_some() && restarted.main_pid != started.main_pid);
        assert_eq!(
            act(unit, ServiceAction::Reload).unwrap().main_pid,
            restarted.main_pid
        );
        assert_eq!(
            act(unit, ServiceAction::Disable).unwrap().unit.autostart,
            Some(Autostart::Disabled)
        );
        assert_eq!(
            act(unit, ServiceAction::Enable).unwrap().unit.autostart,
            Some(Autostart::Enabled)
        );

        let failure = reason(act("zz-failed.service", ServiceAction::Start));
        assert_eq!(failure.reason, ServiceReason::Failed);
        assert!(
            failure.detail.contains("zz-failed.service"),
            "{}",
            failure.detail
        );
        assert_eq!(failure.profile.unwrap().unit.active, ActiveState::Failed);
        // Перечитать настройки служба, которая этого не умеет, не может.
        assert_eq!(
            reason(act("zz-failed.service", ServiceAction::Reload)).reason,
            ServiceReason::Failed
        );
        assert_eq!(
            reason(act("zz-nope.service", ServiceAction::Start)).reason,
            ServiceReason::NotFound
        );
        assert_eq!(
            reason(act("--now", ServiceAction::Stop)).reason,
            ServiceReason::InvalidName
        );
    }

    /// Служба, которая останавливается дольше обычного срока команды,
    /// останавливается с итогом; замаскированная не запускается.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_slow_stop_ends_with_its_outcome_and_a_masked_service_is_refused() {
        let (live, id, _turn) = systemd_server();
        let _scratch = Scratch(&["zz-slow.service", "zz-masked.service"]);
        let mut client = shell();
        client
            .exec_ok(
                "printf '[Unit]\\nDescription=Stops slowly\\n[Service]\\nExecStart=/bin/sleep infinity\\nExecStop=/bin/sleep 40\\n' > /etc/systemd/system/zz-slow.service \
                 && printf '[Service]\\nExecStart=/bin/sleep infinity\\n' > /run/systemd/system/zz-masked.service \
                 && systemctl daemon-reload && systemctl mask zz-masked.service && systemctl start zz-slow.service",
            )
            .unwrap();
        let act =
            |name: &str, action| run_service_action(&live.store, &id, name, action, false, None);
        let began = std::time::Instant::now();
        let stopped = act("zz-slow.service", ServiceAction::Stop).unwrap();
        assert!(
            began.elapsed() >= std::time::Duration::from_secs(39),
            "{:?}",
            began.elapsed()
        );
        assert_eq!(stopped.unit.active, ActiveState::Inactive);

        for action in [ServiceAction::Start, ServiceAction::Enable] {
            assert_eq!(
                reason(act("zz-masked.service", action)).reason,
                ServiceReason::Masked
            );
        }
        assert_eq!(
            client
                .exec_ok("systemctl is-active zz-masked.service || true")
                .unwrap()
                .trim(),
            "inactive"
        );
    }

    /// Службу, через которую подключено приложение, без согласия не
    /// остановить и не выключить.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_the_access_service_is_not_stopped_without_consent() {
        let (live, id, _turn) = systemd_server();
        for action in [ServiceAction::Stop, ServiceAction::Disable] {
            let refused = run_service_action(&live.store, &id, "ssh.service", action, false, None);
            assert_eq!(
                reason(refused).reason,
                ServiceReason::AccessUnit,
                "{action:?}"
            );
        }
        let mut client = shell();
        assert_eq!(
            client
                .exec_ok("systemctl is-active ssh.service; systemctl is-enabled ssh.service")
                .unwrap(),
            "active\nenabled\n"
        );
    }

    /// Сведения о службе и действия с ней: остановка, запуск, автозапуск.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_service_is_described_and_controlled() {
        let (live, id, _turn) = systemd_server();
        let unit = "zz-running.service";
        let act = |action: &str| service_action(&live.store, &id, unit, action, None);
        let details = || service_details(&live.store, &id, unit, None).unwrap();
        let property = |name: &str| {
            details()
                .properties
                .into_iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value)
        };
        act("restart").unwrap();
        act("enable").unwrap();
        assert_eq!(
            details().unit_file.as_deref(),
            Some("/etc/systemd/system/zz-running.service")
        );
        assert!(details().journal.contains("Started zz-running.service"));
        assert_eq!(property("ActiveState").as_deref(), Some("active"));
        assert_eq!(
            property("Description").as_deref(),
            Some("Test service that runs")
        );
        act("reload").unwrap();
        act("stop").unwrap();
        assert_eq!(property("ActiveState").as_deref(), Some("inactive"));
        act("disable").unwrap();
        assert_eq!(property("UnitFileState").as_deref(), Some("disabled"));
        act("enable").unwrap();
        act("start").unwrap();
        assert_eq!(property("ActiveState").as_deref(), Some("active"));
        assert!(act("mask").is_err());
        let error = service_action(&live.store, &id, "zz-failed.service", "start", None);
        assert!(error.unwrap_err().contains("zz-failed.service"));
    }
}
