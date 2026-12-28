//! Перезагрузка и выключение сервера: что назначено, вернётся ли доступ,
//! назначение, отмена и признак новой загрузки.
//!
//! Срок держит сервер (logind), а не приложение: к этому времени оно может быть
//! закрыто. Команда уходит один раз. Её исход — это прочитанный после неё план
//! или слово скрипта о начале, но не код ответа.

mod parse;

use crate::models::{
    AccessAutostart, AccessForecast, BootSign, PlanReading, PowerOutcome, PowerPlan, PowerRequest,
    PowerState, ServerProfile, SshConfigVerdict,
};
use crate::package_manager;
use crate::power_failure::{PowerFailure, PowerReason};
use crate::reboot_need;
use crate::script_output::{new_mark, over_stdin};
use crate::ssh::{
    begin_operation, disconnect_server, finish_operation, with_client, LiveStep, SshClient,
};
use crate::ssh_config_check;
use crate::storage::Store;
use crate::sudo::{root_or_gap, RootAccess};
use crate::AppError;
use std::time::{Duration, Instant};

/// Скрипты раздела; те же файлы проверяют сценарии в `scripts/access/`.
const COMMON_SCRIPT: &str = include_str!("scripts/power_common.sh");
const BOOT_SCRIPT: &str = include_str!("scripts/power_boot.sh");
const ACCESS_SCRIPT: &str = include_str!("scripts/service_access.sh");
const STATE_SCRIPT: &str = include_str!("scripts/power_state.sh");
const CHANGE_SCRIPT: &str = include_str!("scripts/power_change.sh");
/// Предел ответа о состоянии.
const STATE_LIMIT: usize = 256 * 1024;
/// Допустимый срок в минутах. Короче десяти нельзя: за пять минут до срока systemd
/// закрывает вход обычным пользователям, и отменить было бы некому.
const DELAY_MINUTES: std::ops::RangeInclusive<u32> = 10..=1440;
/// Сколько ждать ответа скрипта и сколько — обрыва связи после его слова о
/// начале: дальше сервер либо выключается, либо уже отказал.
const ANSWER_PATIENCE: Duration = Duration::from_secs(60);
const START_PATIENCE: Duration = Duration::from_secs(20);

/// Читает состояние по уже взятому соединению.
fn read(client: &mut SshClient) -> Result<PowerState, AppError> {
    let mark = new_mark();
    let script = [
        package_manager::COMMON_SCRIPT,
        COMMON_SCRIPT,
        BOOT_SCRIPT,
        ACCESS_SCRIPT,
        reboot_need::SCRIPT,
        STATE_SCRIPT,
    ]
    .join("\n");
    let output = client.exec_posix_script_bounded(&script, &[&mark], STATE_LIMIT)?;
    parse::state(&output, &mark).ok_or_else(|| "The server did not report its power state".into())
}

/// Что назначено на сервере, кто на нём работает и нужна ли перезагрузка. Root не
/// нужен.
pub(crate) fn state(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<PowerState, AppError> {
    with_client(store, server_id, operation_id, |client, _| read(client))
}

/// Проверяет, запустится ли сервер SSH после перезагрузки. Ничего не меняет, нужен
/// root.
pub(crate) fn forecast(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<AccessForecast, AppError> {
    with_client(store, server_id, operation_id, |client, profile| {
        root(client, profile, store)?;
        let state = read(client)?;
        Ok(AccessForecast {
            config: ssh_config_check::check(client, profile, store)?,
            access_unit: state.access_unit,
            autostart: state.autostart,
        })
    })
}

/// Способ получить root или отказ с причиной.
fn root(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
) -> Result<RootAccess, AppError> {
    root_or_gap(client, profile, store)?.map_err(|gap| PowerFailure::from_gap(gap).into())
}

/// Почему доступ после перезагрузки пропадёт; `None` — причин не видно.
fn risk(config: &SshConfigVerdict, state: &PowerState) -> Option<String> {
    match (config, state.autostart) {
        (SshConfigVerdict::Invalid { detail }, _) => Some(detail.clone()),
        (_, AccessAutostart::No) => Some(state.access_unit.clone().unwrap_or_default()),
        _ => None,
    }
}

/// Назначает перезагрузку или выключение либо начинает их сразу.
///
/// Без согласия `access_loss_accepted` риск для доступа — отказ. После слова
/// скрипта о начале соединения сервера забываются: они всё равно оборвутся.
pub(crate) fn change(
    store: &Store,
    server_id: &str,
    request: &PowerRequest,
    operation_id: Option<&str>,
) -> Result<PowerOutcome, AppError> {
    if request
        .minutes
        .is_some_and(|minutes| !DELAY_MINUTES.contains(&minutes))
    {
        return Err(PowerFailure::new(PowerReason::BadDelay, "").into());
    }
    let outcome = with_client(store, server_id, operation_id, |client, profile| {
        let access = root(client, profile, store)?;
        if !request.access_loss_accepted {
            let state = read(client)?;
            let config = ssh_config_check::check(client, profile, store)?;
            if let Some(detail) = risk(&config, &state) {
                return Err(PowerFailure::new(PowerReason::AccessAtRisk, &detail).into());
            }
        }
        client.check_cancelled()?;
        // Дальше ответ «отменено» был бы неправдой.
        client.mark_committed();
        client.clear_cancellation();
        let word = parse::word(request.kind);
        let work = match request.minutes {
            Some(minutes) => format!("schedule {word} {minutes}"),
            None => format!("now {word}"),
        };
        match send(client, &access, &work)? {
            Answer::Started => Ok(PowerOutcome::Started),
            Answer::Lost(detail) => Ok(PowerOutcome::Unknown { detail }),
            Answer::Done => match read(client) {
                Ok(state) if planned(&state, request) => Ok(PowerOutcome::Planned {
                    state: Box::new(state),
                }),
                Ok(_) => Err(PowerFailure::new(PowerReason::Failed, "").into()),
                Err(error) => Ok(PowerOutcome::Unknown {
                    detail: error.to_string(),
                }),
            },
        }
    })?;
    if outcome == PowerOutcome::Started {
        disconnect_server(server_id)?;
    }
    Ok(outcome)
}

/// Назначено ли на сервере то, о чём просили.
fn planned(state: &PowerState, request: &PowerRequest) -> bool {
    matches!(&state.plan, PlanReading::Planned { plan } if plan.kind == Some(request.kind))
}

/// Отменяет назначенное, если на сервере всё ещё назначено `plan`, и возвращает
/// состояние после отмены.
pub(crate) fn cancel(
    store: &Store,
    server_id: &str,
    plan: &PowerPlan,
    operation_id: Option<&str>,
) -> Result<PowerState, AppError> {
    // Слово вида уходит в скрипт и сравнивается с ответом сервера.
    let fits = |sign: char| sign.is_ascii_lowercase() || sign == '-';
    if plan.word.is_empty() || !plan.word.chars().all(fits) {
        return Err(PowerFailure::new(PowerReason::Changed, "").into());
    }
    with_client(store, server_id, operation_id, |client, profile| {
        let access = root(client, profile, store)?;
        client.check_cancelled()?;
        // Снятый план отмена операции не вернёт: его состояние нужно прочитать.
        client.mark_committed();
        client.clear_cancellation();
        let work = format!("cancel {} {}", plan.word, plan.at_micros);
        if let Answer::Lost(detail) = send(client, &access, &work)? {
            return Err(detail.into());
        }
        let state = read(client)?;
        match &state.plan {
            PlanReading::Nothing => Ok(state),
            _ => Err(PowerFailure::new(PowerReason::Failed, "").into()),
        }
    })
}

/// Чем ответил скрипт, если не отказал.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    /// Назначено или отменено.
    Done,
    /// Сервер выполняет команду, которая прервёт связь.
    Started,
    /// Связь пропала или ответа нет, исход неизвестен; что случилось, словами.
    Lost(String),
}

/// Отправляет задание скрипту один раз и слушает ответ. Отказ скрипта —
/// `PowerFailure`.
fn send(client: &mut SshClient, access: &RootAccess, work: &str) -> Result<Answer, AppError> {
    let mark = new_mark();
    let script = [package_manager::COMMON_SCRIPT, COMMON_SCRIPT, CHANGE_SCRIPT].join("\n");
    let (command, input) = over_stdin(&script, work, &mark);
    let (command, input) = access.wrap(&command, Some(&input));
    // Пока канала нет, команда точно не ушла: это обычная ошибка связи.
    let channel = client.open_channel()?;
    let (mut output, mut complaint) = (Vec::new(), Vec::new());
    let started_word = format!("{mark} started\n");
    let since = Instant::now();
    let mut started: Option<Instant> = None;
    let result = client.exec_live(
        channel,
        &command,
        input.as_ref().map(|input| input.as_slice()).unwrap_or(&[]),
        |printed, said| {
            output.extend_from_slice(printed);
            if complaint.len() < 4096 {
                complaint.extend_from_slice(said);
            }
            if started.is_none() && contains(&output, started_word.as_bytes()) {
                started = Some(Instant::now());
            }
            let late = match started {
                Some(moment) => moment.elapsed() > START_PATIENCE,
                None => since.elapsed() > ANSWER_PATIENCE,
            };
            if late {
                LiveStep::Finish
            } else {
                LiveStep::Wait
            }
        },
    );
    answer(
        &String::from_utf8_lossy(&output),
        String::from_utf8_lossy(&complaint).trim(),
        &mark,
        result.err().as_ref(),
    )
}

/// Есть ли в выводе эти байты.
fn contains(output: &[u8], wanted: &[u8]) -> bool {
    output.windows(wanted.len()).any(|part| part == wanted)
}

/// Читает ответ скрипта. `broken` — чем оборвалась связь, если оборвалась.
///
/// Последнее слово важнее: сервер мог отказать уже после слова о начале.
fn answer(
    output: &str,
    complaint: &str,
    mark: &str,
    broken: Option<&AppError>,
) -> Result<Answer, AppError> {
    let said = output
        .lines()
        .filter_map(|line| line.strip_prefix(mark)?.strip_prefix(' '))
        .next_back()
        .unwrap_or_default();
    let refuse = |reason, detail: &str| Err(PowerFailure::new(reason, detail).into());
    let mut words = said.splitn(3, ' ');
    match (words.next().unwrap_or_default(), words.next()) {
        ("done", _) => Ok(Answer::Done),
        ("started", _) => Ok(Answer::Started),
        ("refused", Some("busy")) => refuse(PowerReason::Busy, words.next().unwrap_or_default()),
        ("refused", Some("occupied")) => refuse(PowerReason::Occupied, ""),
        ("refused", Some("changed")) => refuse(PowerReason::Changed, ""),
        ("refused", Some("noTimer")) => refuse(PowerReason::NoTimer, ""),
        ("refused", Some("held")) => refuse(PowerReason::Held, complaint),
        ("failed" | "refused", _) => refuse(PowerReason::Failed, complaint),
        _ => match broken {
            Some(error) if error.is_decided() => Err(error.clone()),
            Some(error) => Ok(Answer::Lost(error.to_string())),
            // Скрипт не сказал ни слова, а связь цела: до него не дошло.
            None if !complaint.is_empty() => refuse(PowerReason::Failed, complaint),
            None => Ok(Answer::Lost(
                "The server ended the command without an answer".to_string(),
            )),
        },
    }
}

/// Подключается отдельным соединением и читает признак загрузки. Нужно тому, кто
/// ждёт сервер после перезагрузки: ошибка подключения приходит как есть, и
/// решает по ней вызывающий.
pub(crate) fn probe(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<BootSign, AppError> {
    let profile = store.get_server(server_id)?;
    let operation = begin_operation(operation_id);
    let cancellation = operation.as_ref().map(|handle| handle.cancellation());
    let result = SshClient::connect_with_cancellation(&profile, cancellation.as_ref(), store)
        .and_then(|mut client| {
            let answer = client.exec_posix_script_bounded(
                &format!("{BOOT_SCRIPT}\nboot_sign"),
                &[],
                STATE_LIMIT,
            );
            let _ = client.disconnect();
            parse::boot_sign(answer?.lines())
                .ok_or_else(|| "The server did not report its boot".into())
        });
    finish_operation(operation);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;
    use crate::models::{PackageWork, PowerKind, RebootNeed};

    /// Причина отказа из ответа.
    fn reason(output: &str, complaint: &str) -> (PowerReason, String) {
        let error = answer(output, complaint, "M", None).unwrap_err();
        let failure = PowerFailure::of(&error).unwrap();
        (failure.reason, failure.detail.clone())
    }

    /// Каждое слово скрипта — своя причина, а слова программ — только подробность.
    #[test]
    fn refusals_are_told_apart_by_the_words_of_the_script() {
        assert_eq!(
            reason("M refused busy apt-get\n", ""),
            (PowerReason::Busy, "apt-get".to_string())
        );
        for (word, wanted) in [
            ("occupied", PowerReason::Occupied),
            ("changed", PowerReason::Changed),
            ("noTimer", PowerReason::NoTimer),
            ("held", PowerReason::Held),
        ] {
            assert_eq!(reason(&format!("M refused {word}\n"), "").0, wanted);
        }
        assert_eq!(
            reason("M failed\n", "Call failed: refused busy"),
            (PowerReason::Failed, "Call failed: refused busy".to_string())
        );
        // Без метки это слова сервера, а не скрипта.
        assert_eq!(reason("done\nstarted\n", "sudo: no").0, PowerReason::Failed);
    }

    /// До слова о начале обрыв — неизвестный исход, после него — ожидаемый; отказ
    /// после начала остаётся отказом.
    #[test]
    fn a_lost_connection_means_different_things() {
        let broken = AppError::from("Could not read remote output: broken pipe");
        let lost = Some(&broken);
        assert_eq!(answer("M started\n", "", "M", lost), Ok(Answer::Started));
        assert_eq!(answer("M started\n", "", "M", None), Ok(Answer::Started));
        assert!(matches!(answer("", "", "M", lost), Ok(Answer::Lost(_))));
        assert!(matches!(answer("", "", "M", None), Ok(Answer::Lost(_))));
        assert_eq!(answer("M done\n", "", "M", lost), Ok(Answer::Done));
        assert_eq!(
            reason("M started\nM refused held\n", "Access denied").0,
            PowerReason::Held
        );
    }

    /// Состояние с этим автозапуском службы доступа.
    fn state_with(autostart: AccessAutostart) -> PowerState {
        PowerState {
            server_time: 0,
            boot: BootSign {
                boot_id: "id".to_string(),
                init_started: String::new(),
            },
            keeps_time: true,
            plan: PlanReading::Nothing,
            login_closed: false,
            people: None,
            holders: Vec::new(),
            work: PackageWork::Idle,
            interrupted: false,
            access_unit: Some("ssh.service".to_string()),
            autostart,
            reboot: RebootNeed::Unknown {
                running: String::new(),
            },
        }
    }

    /// Рискованно только известное: «неизвестно» — не риск, а слова на экране.
    #[test]
    fn a_risk_needs_a_known_reason() {
        let invalid = SshConfigVerdict::Invalid {
            detail: "line 1".to_string(),
        };
        assert_eq!(
            risk(&invalid, &state_with(AccessAutostart::Yes)).as_deref(),
            Some("line 1")
        );
        assert_eq!(
            risk(&SshConfigVerdict::Valid, &state_with(AccessAutostart::No)).as_deref(),
            Some("ssh.service")
        );
        for config in [SshConfigVerdict::Valid, SshConfigVerdict::Unknown] {
            for autostart in [AccessAutostart::Yes, AccessAutostart::Unknown] {
                assert_eq!(risk(&config, &state_with(autostart)), None);
            }
        }
    }

    /// Назначенное чужое успехом не считается.
    #[test]
    fn a_plan_of_another_kind_is_not_ours() {
        let request = PowerRequest {
            kind: PowerKind::Reboot,
            minutes: Some(10),
            access_loss_accepted: false,
        };
        let mut state = state_with(AccessAutostart::Yes);
        assert!(!planned(&state, &request));
        for (kind, ours) in [(PowerKind::Reboot, true), (PowerKind::PowerOff, false)] {
            state.plan = PlanReading::Planned {
                plan: PowerPlan {
                    kind: Some(kind),
                    word: parse::word(kind).to_string(),
                    at_micros: 1,
                    message: String::new(),
                },
            };
            assert_eq!(planned(&state, &request), ours);
        }
    }
}

#[cfg(test)]
mod live_tests;
