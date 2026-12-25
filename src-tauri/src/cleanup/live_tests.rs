//! Очистки на настоящих серверах; серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::ssh::live_tests::{docker_server, logind_server, Live};
use crate::ssh::with_client;

/// Причина отказа.
fn reason<T: std::fmt::Debug>(result: Result<T, String>) -> CleanupReason {
    let error = result.unwrap_err();
    CleanupFailure::parse(&error)
        .unwrap_or_else(|| panic!("not a refusal: {error}"))
        .reason
}

/// Выполняет команду от root и возвращает её вывод.
fn sh(live: &Live, id: &str, command: &str) -> String {
    with_client(&live.store, id, None, |client, _| client.exec_ok(command)).unwrap()
}

/// Настоящий журнал в сотни мегабайт: места стало меньше, файл с последними
/// записями цел. Обычному пользователю ничего не прочитано и ничего не удалено.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_journal_keeps_its_last_records() {
    let Some((live, id, _turn)) = logind_server() else {
        return;
    };
    sh(
        &live,
        &id,
        "printf '[Journal]\\nRateLimitIntervalSec=0\\nSystemMaxUse=1G\\n' > /etc/systemd/journald.conf && mkdir -p /var/log/journal && systemctl restart systemd-journald && base64 -w 900 /dev/urandom | head -c 220000000 | systemd-cat -t sbx-fill && echo sbx-last | systemd-cat -t sbx && sleep 1 && journalctl --sync",
    );
    let before = sizes(&live.store, &id, None).unwrap();
    assert_eq!(before.gap, None);
    assert!(before.journal_bytes.unwrap() > 200_000_000, "{before:?}");
    assert_eq!(before.manager, "apt");
    assert!(before.packages_bytes.is_some());
    assert_eq!(before.containers, None);

    let plain = live.trusted_server_as(2228, "plain").id;
    let closed = sizes(&live.store, &plain, None).unwrap();
    assert_eq!(closed.gap.unwrap().reason, RightsGap::NeedsRoot);
    assert_eq!(closed.journal_bytes, None);
    let job = CleanupJob::Journal {
        keep_megabytes: 100,
    };
    assert_eq!(
        reason(run(&live.store, &plain, &job, None)),
        CleanupReason::NeedsRoot
    );
    assert_eq!(
        reason(run(
            &live.store,
            &id,
            &CleanupJob::Journal { keep_megabytes: 1 },
            None
        )),
        CleanupReason::BadKeep
    );

    let CleanupOutcome::Measured {
        before_bytes,
        after_bytes,
    } = run(&live.store, &id, &job, None).unwrap()
    else {
        panic!("the journal was not measured");
    };
    assert!(
        before_bytes > 200_000_000 && after_bytes < 140_000_000,
        "{before_bytes} {after_bytes}"
    );
    assert!(sh(&live, &id, "journalctl -t sbx --no-pager").contains("sbx-last"));
    let writing = sh(&live, &id, "stat -c %s /var/log/journal/*/system.journal");
    assert!(writing.trim().parse::<u64>().unwrap() <= after_bytes);
}

/// Удалены только безымянный образ и кэш сборки: образ с именем, остановленный
/// контейнер и том на месте.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_only_nameless_images_are_removed() {
    let Some((live, id, _turn)) = docker_server() else {
        return;
    };
    sh(
        &live,
        &id,
        "docker volume create sbx-kept && docker create --name sbx-stopped alpine:3 true && docker tag alpine:3 sbx-named:1 && for tag in '-t sbx-built:1' ''; do printf 'FROM alpine:3\\nRUN echo \"%s\" > /text\\n' \"$tag\" | docker build -q $tag -; done",
    );
    let found = sizes(&live.store, &id, None).unwrap().containers.unwrap();
    assert_eq!(found.program, "docker");
    assert_eq!(found.images, Some(1), "{found:?}");
    assert!(found.build_cache.is_some());
    let CleanupOutcome::Containers {
        images_removed,
        images_freed,
        cache_freed,
        problem,
    } = run(&live.store, &id, &CleanupJob::Containers, None).unwrap()
    else {
        panic!("the images were not cleaned");
    };
    assert_eq!((images_removed, problem.as_str()), (Some(1), ""));
    assert!(images_freed.is_some() && cache_freed.is_some());
    let left = sh(
        &live,
        &id,
        "docker image ls --format '{{.Repository}}'; docker ps -a --format '{{.Names}}'; docker volume ls -q",
    );
    for kept in ["sbx-named", "sbx-built", "sbx-stopped", "sbx-kept"] {
        assert!(left.contains(kept), "{kept} is gone: {left}");
    }
}
