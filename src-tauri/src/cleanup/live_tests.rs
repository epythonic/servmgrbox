//! Очистки на настоящих серверах; серверы и запуск описаны в
//! `remote_write::live_tests`.

use super::*;
use crate::app_error::Refusal;
use crate::server_call::ServerCall;
use crate::ssh::live_tests::{cancel_in_the_middle, docker_server, logind_server, Live};
use crate::ssh::with_client;
use crate::AppError;

/// Причина отказа.
fn reason<T: std::fmt::Debug>(result: Result<T, AppError>) -> CleanupReason {
    let error = result.unwrap_err();
    CleanupFailure::of(&error)
        .unwrap_or_else(|| panic!("not a refusal: {error}"))
        .reason
}

/// Выполняет команду от root и возвращает её вывод.
fn sh(live: &Live, id: &str, command: &str) -> String {
    with_client(&ServerCall::new(&live.store, id), |client, _| {
        client.exec_ok(command)
    })
    .unwrap()
}

/// Настоящий журнал в сотни мегабайт: места стало меньше, файл с последними
/// записями цел. Обычному пользователю ничего не прочитано и ничего не удалено.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_journal_keeps_its_last_records() {
    let Some((live, id, _turn)) = logind_server() else {
        return;
    };
    // journald дочитывает заполнение и после того, как его отправили: без ожидания
    // запись sbx-last встала бы посреди него и могла уйти в файл, который удаляют.
    sh(
        &live,
        &id,
        "printf '[Journal]\\nRateLimitIntervalSec=0\\nSystemMaxUse=1G\\n' > /etc/systemd/journald.conf && mkdir -p /var/log/journal && systemctl restart systemd-journald && base64 -w 900 /dev/urandom | head -c 220000000 | systemd-cat -t sbx-fill && sleep 2 && journalctl --sync && echo sbx-last | systemd-cat -t sbx && sleep 1 && journalctl --sync",
    );
    assert!(sh(
        &live,
        &id,
        "journalctl -t sbx -t sbx-fill -n 1 -o cat --no-pager"
    )
    .contains("sbx-last"));
    let before = sizes(&ServerCall::new(&live.store, &id)).unwrap();
    assert_eq!(before.gap, None);
    assert!(before.journal_bytes.unwrap() > 200_000_000, "{before:?}");
    assert_eq!(before.manager, "apt");
    assert!(before.packages_bytes.is_some());
    assert_eq!(before.containers, None);

    let plain = live.trusted_server_as(2228, "plain").id;
    let closed = sizes(&ServerCall::new(&live.store, &plain)).unwrap();
    assert_eq!(closed.gap.unwrap().reason, RightsGap::NeedsRoot);
    assert_eq!(closed.journal_bytes, None);
    let job = CleanupJob::Journal {
        keep_megabytes: 100,
    };
    assert_eq!(
        reason(run(&ServerCall::new(&live.store, &plain), &job)),
        CleanupReason::NeedsRoot
    );
    assert_eq!(
        reason(run(
            &ServerCall::new(&live.store, &id),
            &CleanupJob::Journal { keep_megabytes: 1 }
        )),
        CleanupReason::BadKeep
    );

    let CleanupOutcome::Measured {
        before_bytes,
        after_bytes,
    } = run(&ServerCall::new(&live.store, &id), &job).unwrap()
    else {
        panic!("the journal was not measured");
    };
    println!("the journal: {before_bytes} -> {after_bytes}");
    // Рабочий файл не удаляется и бывает до 128 МиБ, рядом лежат файлы пользователей.
    assert!(
        before_bytes > 200_000_000 && after_bytes < 160_000_000,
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
    let found = sizes(&ServerCall::new(&live.store, &id))
        .unwrap()
        .containers
        .unwrap();
    assert_eq!(found.program, "docker");
    assert_eq!(found.images, Some(1), "{found:?}");
    assert!(found.build_cache.is_some());
    let CleanupOutcome::Containers {
        images_removed,
        images_freed,
        cache_freed,
        problem,
    } = run(&ServerCall::new(&live.store, &id), &CleanupJob::Containers).unwrap()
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

/// Docker отвечает только root, а root недоступен: это сказано, а не стало
/// ошибкой всего ответа.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_closed_docker_does_not_hide_the_rest() {
    let Some((live, _, _turn)) = docker_server() else {
        return;
    };
    let plain = live.trusted_server_as(2226, "cshuser").id;
    let found = sizes(&ServerCall::new(&live.store, &plain)).unwrap();
    assert_eq!(
        found.gap.as_ref().map(|gap| gap.reason),
        Some(RightsGap::NeedsRoot)
    );
    assert_eq!(found.containers, None);
    assert!(found.containers_closed, "{found:?}");
}

/// Отмена, которая пришла посреди удаления, не выдаёт его за отменённое.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_late_cancellation_does_not_hide_the_outcome() {
    let Some((live, id, _turn)) = docker_server() else {
        return;
    };
    sh(
        &live,
        &id,
        "printf 'FROM alpine:3\\nRUN echo late > /text\\n' | docker build -q -",
    );
    let cancelling = cancel_in_the_middle(
        "127.0.0.1:2226",
        "/usr/local/sbin/docker",
        "/usr/local/bin/docker",
        "image\\ prune*",
        "live-clean-late",
    );
    let outcome = run(
        &ServerCall::new(&live.store, &id).within("live-clean-late"),
        &CleanupJob::Containers,
    );
    cancelling.join().unwrap();
    assert!(
        matches!(
            outcome,
            Ok(CleanupOutcome::Containers {
                images_removed: Some(1),
                ..
            })
        ),
        "{outcome:?}"
    );
}
