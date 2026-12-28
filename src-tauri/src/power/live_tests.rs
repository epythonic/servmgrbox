//! Перезагрузка на настоящих systemd и logind: `sbx-debian-logind`. Серверы и
//! запуск описаны в `remote_write::live_tests`.

use super::*;
use crate::app_error::Refusal;
use crate::power::PowerKind;
use crate::remote_write::live_tests::firewall_server_turn;
use crate::server_call::ServerCall;
use crate::ssh::live_tests::{
    cancel_in_the_middle, fw_server, logind_server, systemd_server, Live,
};
use crate::AppError;

/// Причина отказа.
fn reason<T: std::fmt::Debug>(result: Result<T, AppError>) -> PowerReason {
    let error = result.unwrap_err();
    PowerFailure::of(&error)
        .unwrap_or_else(|| panic!("not a refusal: {error}"))
        .reason
}

/// Просьба без согласия на потерю доступа.
fn asked(kind: PowerKind, minutes: Option<u32>) -> PowerRequest {
    PowerRequest {
        kind,
        minutes,
        access_loss_accepted: false,
    }
}

/// Выполняет команду от root и возвращает её вывод.
fn sh(live: &Live, id: &str, command: &str) -> String {
    with_client(&ServerCall::new(&live.store, id), |client, _| {
        client.exec_ok(command)
    })
    .unwrap()
}

/// План из состояния.
fn plan_of(state: &PowerState) -> &PowerPlan {
    match &state.plan {
        PlanReading::Planned { plan } => plan,
        other => panic!("nothing is planned: {other:?}"),
    }
}

/// Назначенное видит и обычный пользователь, второе действие его не заменяет, а
/// отменяется только показанное.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_plan_is_kept_by_the_server_and_cancelled_as_shown() {
    let Some((live, id, _turn)) = logind_server() else {
        return;
    };
    let before = state(&ServerCall::new(&live.store, &id)).unwrap();
    assert!(before.keeps_time, "{before:?}");
    assert_eq!(before.plan, PlanReading::Nothing);
    assert_eq!(before.access_unit.as_deref(), Some("ssh.service"));
    assert_eq!(before.autostart, AccessAutostart::Yes);
    assert!(before.people.is_some());

    let outcome = change(
        &ServerCall::new(&live.store, &id),
        &asked(PowerKind::Reboot, Some(10)),
    )
    .unwrap();
    let PowerOutcome::Planned { state: planned } = outcome else {
        panic!("{outcome:?}");
    };
    let plan = plan_of(&planned).clone();
    assert_eq!(plan.kind, Some(PowerKind::Reboot));
    assert_eq!(plan.message, "Scheduled by servmgrbox");
    let left = plan.at_micros as i64 / 1_000_000 - planned.server_time;
    assert!((590..=600).contains(&left), "{left}");
    assert!(!planned.login_closed);

    let plain = live.trusted_server_as(2228, "plain").id;
    let seen = state(&ServerCall::new(&live.store, &plain)).unwrap();
    assert_eq!(plan_of(&seen), &plan);
    assert_eq!(
        reason(cancel(&ServerCall::new(&live.store, &plain), &plan)),
        PowerReason::NeedsRoot
    );
    for request in [
        asked(PowerKind::PowerOff, Some(20)),
        asked(PowerKind::Reboot, None),
    ] {
        assert_eq!(
            reason(change(&ServerCall::new(&live.store, &id), &request)),
            PowerReason::Occupied
        );
    }
    let other = PowerPlan {
        at_micros: plan.at_micros + 1,
        ..plan.clone()
    };
    assert_eq!(
        reason(cancel(&ServerCall::new(&live.store, &id), &other)),
        PowerReason::Changed
    );
    // Через sudo отмена идёт так же.
    let admin = live.trusted_server_as(2228, "fwadmin").id;
    let after = cancel(&ServerCall::new(&live.store, &admin), &plan).unwrap();
    assert_eq!(after.plan, PlanReading::Nothing);
    assert_eq!(
        reason(cancel(&ServerCall::new(&live.store, &id), &plan)),
        PowerReason::Changed
    );
}

/// Без согласия сломанные настройки SSH и выключенный автозапуск — отказ, и на
/// сервере ничего не назначено.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_risk_for_the_access_needs_consent() {
    let Some((live, id, _turn)) = logind_server() else {
        return;
    };
    let request = asked(PowerKind::Reboot, Some(10));
    let broken = "/etc/ssh/sshd_config.d/zz-broken.conf";
    sh(&live, &id, &format!("echo 'Nonsense yes' > {broken}"));
    let told = forecast(&ServerCall::new(&live.store, &id));
    let refused = change(&ServerCall::new(&live.store, &id), &request);
    sh(&live, &id, &format!("rm {broken}"));
    let told = told.unwrap();
    assert!(
        matches!(&told.config, SshConfigVerdict::Invalid { detail } if detail.contains("Nonsense")),
        "{told:?}"
    );
    assert_eq!(reason(refused), PowerReason::AccessAtRisk);

    sh(&live, &id, "systemctl disable ssh.service 2>&1");
    let told = forecast(&ServerCall::new(&live.store, &id));
    let refused = change(&ServerCall::new(&live.store, &id), &request);
    let agreed = change(
        &ServerCall::new(&live.store, &id),
        &PowerRequest {
            access_loss_accepted: true,
            ..request.clone()
        },
    );
    sh(&live, &id, "systemctl enable ssh.service 2>&1");
    let told = told.unwrap();
    assert_eq!(told.config, SshConfigVerdict::Valid);
    assert_eq!(told.autostart, AccessAutostart::No);
    assert_eq!(reason(refused), PowerReason::AccessAtRisk);
    let PowerOutcome::Planned { state: planned } = agreed.unwrap() else {
        panic!("the agreed reboot was not planned");
    };
    cancel(&ServerCall::new(&live.store, &id), plan_of(&planned)).unwrap();

    let plain = live.trusted_server_as(2228, "plain").id;
    assert_eq!(
        reason(forecast(&ServerCall::new(&live.store, &plain))),
        PowerReason::NeedsRoot
    );
    assert_eq!(
        reason(change(
            &ServerCall::new(&live.store, &id),
            &asked(PowerKind::Reboot, Some(9))
        )),
        PowerReason::BadDelay
    );
    assert_eq!(
        state(&ServerCall::new(&live.store, &id)).unwrap().plan,
        PlanReading::Nothing
    );
}

/// Программа, которая просит не выключать сервер, и занятый менеджер пакетов
/// названы; занятость — отказ.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_work_of_others_is_named() {
    let Some((live, id, _turn)) = logind_server() else {
        return;
    };
    sh(
        &live,
        &id,
        "systemd-run -q --unit sbx-holder systemd-inhibit --what=shutdown --who='my \"backup\"' --why='two words' --mode=block sleep 60; systemd-run -q --unit sbx-lock perl -e 'use Fcntl \":flock\"; open F, \">\", \"/var/lib/dpkg/lock-frontend\"; flock F, LOCK_EX or die; sleep 60'; sleep 1",
    );
    let seen = state(&ServerCall::new(&live.store, &id));
    let refused = change(
        &ServerCall::new(&live.store, &id),
        &asked(PowerKind::Reboot, Some(10)),
    );
    sh(&live, &id, "systemctl stop sbx-holder sbx-lock");
    let seen = seen.unwrap();
    assert_eq!(seen.holders.len(), 1, "{seen:?}");
    assert_eq!(seen.holders[0].who, "my \"backup\"");
    assert_eq!(seen.holders[0].why, "two words");
    assert_eq!(reason(refused), PowerReason::Busy);
}

/// Настоящая перезагрузка: начало названо, прежняя загрузка отличается от новой,
/// и к серверу снова можно подключиться.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_reboot_is_known_by_the_sign_of_the_boot() {
    let Some((live, id, _turn)) = logind_server() else {
        return;
    };
    let before = state(&ServerCall::new(&live.store, &id)).unwrap().boot;
    assert_eq!(probe(&ServerCall::new(&live.store, &id)).unwrap(), before);
    assert_eq!(
        change(
            &ServerCall::new(&live.store, &id),
            &asked(PowerKind::Reboot, None)
        )
        .unwrap(),
        PowerOutcome::Started
    );
    let since = Instant::now();
    let after = loop {
        assert!(since.elapsed() < Duration::from_secs(60), "no return");
        match probe(&ServerCall::new(&live.store, &id)) {
            Ok(sign) if sign != before => break sign,
            _ => std::thread::sleep(Duration::from_secs(1)),
        }
    };
    assert_ne!(after.init_started, before.init_started);
    let state = state(&ServerCall::new(&live.store, &id)).unwrap();
    assert_eq!((state.boot, state.plan), (after, PlanReading::Nothing));
}

/// Без D-Bus срок держать нечем: отказ вместо немедленной перезагрузки, которой
/// отвечает на это программа shutdown. На Alpine — так же.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_without_logind_there_is_no_delay() {
    let check = |live: &Live, id: &str| {
        let before = state(&ServerCall::new(&live.store, id)).unwrap();
        assert!(!before.keeps_time);
        assert_eq!(before.plan, PlanReading::Unknown);
        assert_eq!(
            reason(change(
                &ServerCall::new(&live.store, id),
                &asked(PowerKind::Reboot, Some(10))
            )),
            PowerReason::NoTimer
        );
        assert_eq!(
            state(&ServerCall::new(&live.store, id)).unwrap().boot,
            before.boot
        );
    };
    {
        let (debian, id, _turn) = systemd_server();
        check(&debian, &id);
    }
    // В очередь с тестами пакетов: при работающем apk отказ был бы другим.
    let _turn = firewall_server_turn();
    let (alpine, id) = fw_server();
    check(&alpine, &id);
    let told = forecast(&ServerCall::new(&alpine.store, &id)).unwrap();
    assert_eq!(told.config, SshConfigVerdict::Valid);
    assert_eq!(told.autostart, AccessAutostart::Unknown);
}

/// Отмена, которая пришла посреди изменения, не скрывает, что оно случилось: и
/// назначенное, и снятое прочитано с сервера.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_late_cancellation_does_not_hide_the_change() {
    let Some((live, id, _turn)) = logind_server() else {
        return;
    };
    let middle = |words, operation| {
        cancel_in_the_middle(
            "127.0.0.1:2228",
            "/usr/local/bin/busctl",
            "/usr/bin/busctl",
            words,
            operation,
        )
    };
    let cancelling = middle("*ScheduleShutdown*", "live-plan-late");
    let request = asked(PowerKind::Reboot, Some(10));
    let outcome = change(
        &ServerCall::new(&live.store, &id).within("live-plan-late"),
        &request,
    );
    cancelling.join().unwrap();
    let Ok(PowerOutcome::Planned { state: planned }) = outcome else {
        panic!("{outcome:?}");
    };

    let cancelling = middle("*CancelScheduledShutdown*", "live-unplan-late");
    let after = cancel(
        &ServerCall::new(&live.store, &id).within("live-unplan-late"),
        plan_of(&planned),
    );
    cancelling.join().unwrap();
    assert_eq!(after.unwrap().plan, PlanReading::Nothing);
}
