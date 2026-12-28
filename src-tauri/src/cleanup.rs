//! Готовые очистки сервера: журнал systemd, скачанные файлы пакетов, образы без
//! имени и кэш сборки.
//!
//! Что удаляется, решает программа сервера, а не приложение. Очистка уходит один
//! раз; результат — занятое, измеренное снова, или слова самой программы
//! контейнеров. Контейнеры, тома, сети и образы с именами не удаляются никогда.

mod models;

pub(crate) use self::models::*;
use crate::cleanup_failure::{CleanupFailure, CleanupReason};
use crate::container_runtime::{self, find};
use crate::container_usage;
use crate::models::ServerProfile;
use crate::package_manager;
use crate::script_output::{new_mark, sections};
use crate::ssh::{
    command_error, with_long_work_client, ContainerRuntime, ExecOutput, SshClient,
    LONG_COMMAND_TIMEOUT,
};
use crate::storage::Store;
use crate::sudo::{root_gap, run_root_script, RootGap};
use crate::sudo::{MeasureGap, RightsGap};
use crate::AppError;

/// Скрипты очистки; те же файлы проверяют сценарии в `scripts/packages/`.
const COMMON_SCRIPT: &str = include_str!("scripts/cleanup_common.sh");
const SIZES_SCRIPT: &str = include_str!("scripts/cleanup_sizes.sh");
const RUN_SCRIPT: &str = include_str!("scripts/cleanup_run.sh");
/// Сколько журнала можно оставить, мегабайт. Меньше сотни незачем: один файл
/// журнала бывает больше, а удаляется он целиком.
const KEEP_MEGABYTES: std::ops::RangeInclusive<u32> = 100..=10_000;
/// Предел ответа программы контейнеров: имена удалённых образов.
const CONTAINERS_LIMIT: usize = 1024 * 1024;

/// Скрипт вместе с общими частями.
fn script(body: &str) -> String {
    [package_manager::COMMON_SCRIPT, COMMON_SCRIPT, body].join("\n")
}

/// Занятое журналом и файлами пакетов и то, что осталось от образов. Ничего не
/// меняет. Без root журнал и пакеты не читаются, а причина названа.
///
/// `docker system df` на большом сервере медленный, поэтому чтение идёт по второму
/// соединению.
pub(crate) fn sizes(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<CleanupSizes, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let gap = root_gap(client, profile, store)?;
        let mut found = CleanupSizes {
            gap: None,
            journal_bytes: None,
            manager: String::new(),
            packages_bytes: None,
            containers: None,
            containers_closed: false,
            containers_detail: String::new(),
        };
        let rootless = gap.is_some();
        match gap {
            Some(gap) => found.gap = Some(told(gap)),
            None => {
                let mark = new_mark();
                let output = run_root_script(
                    client,
                    profile,
                    store,
                    &script(SIZES_SCRIPT),
                    &[&mark],
                    LONG_COMMAND_TIMEOUT,
                )?;
                read_sizes(&output.stdout, &mark, &mut found)
                    .ok_or_else(|| command_error(&output))?;
            }
        }
        client.check_cancelled()?;
        match find(client)? {
            // Без root программа не ответит, а ошибка sudo скрыла бы остальное.
            Ok(runtime) if runtime.as_root && rootless => found.containers_closed = true,
            Ok(runtime) => {
                found.containers = Some(leftovers(client, profile, store, &runtime)?);
            }
            Err(detail) => found.containers_detail = detail,
        }
        Ok(found)
    })
}

/// Причина для экрана: что прочитать без root не удалось.
fn told(gap: RootGap) -> MeasureGap {
    let (reason, detail) = match gap {
        RootGap::NeedsRoot(detail) => (RightsGap::NeedsRoot, detail),
        RootGap::PasswordMissing => (RightsGap::PasswordMissing, String::new()),
        RootGap::PasswordRejected => (RightsGap::PasswordRejected, String::new()),
    };
    MeasureGap { reason, detail }
}

/// Читает ответ `cleanup_sizes.sh`; `None` — он не дошёл до конца.
fn read_sizes(output: &str, mark: &str, found: &mut CleanupSizes) -> Option<()> {
    let parts = sections(output, mark);
    parts.get("end")?;
    let first = |name: &str| parts.get(name)?.first().map(|line| line.trim());
    let bytes = |name: &str| first(name)?.parse::<u64>().ok().map(|size| size * 1024);
    found.journal_bytes = bytes("journal");
    found.manager = first("manager").unwrap_or_default().to_string();
    found.packages_bytes = bytes("packages");
    Some(())
}

/// Образы без имени и кэш сборки.
fn leftovers(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
) -> Result<ContainerLeftovers, AppError> {
    Ok(ContainerLeftovers {
        program: runtime.program.clone(),
        images: nameless_images(client, profile, store, runtime)?,
        build_cache: container_usage::read(client, profile, store, runtime)?
            .ok()
            .and_then(|kinds| kinds.into_iter().find(|kind| kind.name == "Build Cache"))
            .map(|kind| kind.size),
    })
}

/// Запускает команду программы контейнеров с нужными ей правами.
fn ask(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    words: &str,
) -> Result<ExecOutput, AppError> {
    container_runtime::run(
        client,
        profile,
        store,
        runtime,
        &format!("{} {words}", runtime.program),
        Some(CONTAINERS_LIMIT),
        LONG_COMMAND_TIMEOUT,
    )
}

/// Сколько образов без имени; `None` — программа не ответила.
fn nameless_images(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
) -> Result<Option<u32>, AppError> {
    let output = ask(
        client,
        profile,
        store,
        runtime,
        "image ls -q --no-trunc --filter dangling=true",
    )?;
    Ok((output.exit_code == 0).then(|| {
        let mut names: Vec<&str> = output
            .stdout
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        names.sort_unstable();
        names.dedup();
        u32::try_from(names.len()).unwrap_or(u32::MAX)
    }))
}

/// Выполняет очистку один раз и измеряет, что она освободила.
pub(crate) fn run(
    store: &Store,
    server_id: &str,
    job: &CleanupJob,
    operation_id: Option<&str>,
) -> Result<CleanupOutcome, AppError> {
    let (kind, keep) = match job {
        CleanupJob::Containers => {
            return with_long_work_client(store, server_id, operation_id, |client, profile| {
                clean_containers(client, profile, store)
            });
        }
        CleanupJob::Journal { keep_megabytes } if !KEEP_MEGABYTES.contains(keep_megabytes) => {
            return Err(CleanupFailure::new(CleanupReason::BadKeep, "").into());
        }
        CleanupJob::Journal { keep_megabytes } => ("journal", keep_megabytes.to_string()),
        CleanupJob::Packages => ("packages", String::new()),
    };
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        if let Some(gap) = root_gap(client, profile, store)? {
            return Err(CleanupFailure::from_gap(gap).into());
        }
        client.check_cancelled()?;
        // Дальше ответ «отменено» был бы неправдой: скрипт дойдёт до конца.
        client.mark_committed();
        client.clear_cancellation();
        let mark = new_mark();
        let answer = run_root_script(
            client,
            profile,
            store,
            &script(RUN_SCRIPT),
            &[&mark, kind, &keep],
            LONG_COMMAND_TIMEOUT,
        );
        match answer {
            Ok(output) => measured(&output, &mark),
            Err(error) => lost(error),
        }
    })
}

/// Исход без ответа: связь пропала. Служебные ошибки уходят как есть.
fn lost(error: AppError) -> Result<CleanupOutcome, AppError> {
    match error {
        AppError::Message { message } => Ok(CleanupOutcome::Unknown { detail: message }),
        decided => Err(decided),
    }
}

/// Читает ответ `cleanup_run.sh`.
fn measured(output: &ExecOutput, mark: &str) -> Result<CleanupOutcome, AppError> {
    let said = |name: &str| {
        output.stdout.lines().find_map(|line| {
            line.strip_prefix(mark)?
                .strip_prefix(' ')?
                .strip_prefix(name)?
                .strip_prefix(' ')
        })
    };
    let refuse = |reason, detail: &str| Err(CleanupFailure::new(reason, detail).into());
    if let Some(word) = said("refused") {
        return match word.split_once(' ').unwrap_or((word, "")) {
            ("busy", program) => refuse(CleanupReason::Busy, program),
            ("absent", _) => refuse(CleanupReason::Absent, ""),
            _ => refuse(CleanupReason::Failed, &command_error(output)),
        };
    }
    let bytes = |name| {
        said(name)?
            .trim()
            .parse::<u64>()
            .ok()
            .map(|size| size * 1024)
    };
    match (bytes("before"), bytes("after"), said("code")) {
        (Some(before_bytes), Some(after_bytes), Some("0")) => Ok(CleanupOutcome::Measured {
            before_bytes,
            after_bytes,
        }),
        _ => refuse(CleanupReason::Failed, &command_error(output)),
    }
}

/// Удаляет образы без имени, а у Docker и кэш сборки.
fn clean_containers(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
) -> Result<CleanupOutcome, AppError> {
    let runtime = find(client)?.map_err(|detail| {
        AppError::from(CleanupFailure::new(CleanupReason::Unavailable, &detail))
    })?;
    if runtime.as_root {
        if let Some(gap) = root_gap(client, profile, store)? {
            return Err(CleanupFailure::from_gap(gap).into());
        }
    }
    let before = nameless_images(client, profile, store, &runtime)?;
    client.check_cancelled()?;
    // Дальше отмена не должна прервать чтение ответа: удаление уже идёт.
    client.mark_committed();
    client.clear_cancellation();
    let images = match ask(client, profile, store, &runtime, "image prune -f") {
        Ok(output) => output,
        Err(error) => return lost(error),
    };
    if images.exit_code != 0 {
        return Err(CleanupFailure::new(CleanupReason::Failed, &command_error(&images)).into());
    }
    // У Podman отдельного кэша сборки нет.
    let cache = (runtime.program == "docker")
        .then(|| ask(client, profile, store, &runtime, "builder prune -f"))
        .transpose();
    let cache = match cache {
        Ok(output) => output,
        Err(error) => return lost(error),
    };
    // Удаление уже закончилось: непрочитанный остаток его не отменяет.
    let after = nameless_images(client, profile, store, &runtime)
        .ok()
        .flatten();
    Ok(CleanupOutcome::Containers {
        images_removed: before
            .zip(after)
            .map(|(before, after)| before.saturating_sub(after)),
        images_freed: freed(&images.stdout),
        cache_freed: cache
            .as_ref()
            .filter(|output| output.exit_code == 0)
            .and_then(|output| freed(&output.stdout)),
        problem: cache
            .filter(|output| output.exit_code != 0)
            .map(|output| command_error(&output))
            .unwrap_or_default(),
    })
}

/// Сколько освобождено, словами Docker: «Total reclaimed space: 1.2GB» у образов и
/// «Total: 1.2GB» у кэша. `None` — программа этого не говорит.
fn freed(output: &str) -> Option<String> {
    let line = output
        .lines()
        .rev()
        .find(|line| line.starts_with("Total"))?;
    let (_, size) = line.split_once(':')?;
    let size = size.trim();
    (!size.is_empty()).then(|| size.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Ответ скрипта очистки.
    fn output(stdout: &str) -> ExecOutput {
        ExecOutput {
            stdout: stdout.to_string(),
            stderr: "Vacuuming done, freed 244.4M".to_string(),
            exit_code: 0,
            truncated: false,
        }
    }

    /// Причина отказа.
    fn reason(stdout: &str) -> CleanupReason {
        let error = measured(&output(stdout), "M").unwrap_err();
        CleanupFailure::of(&error).unwrap().reason
    }

    /// Успех — это два размера и код 0; всё остальное успехом не названо.
    #[test]
    fn an_outcome_needs_both_sizes_and_the_code() {
        assert_eq!(
            measured(&output("M before 307700\nM after 65100\nM code 0\n"), "M"),
            Ok(CleanupOutcome::Measured {
                before_bytes: 307_700 * 1024,
                after_bytes: 65_100 * 1024,
            })
        );
        assert_eq!(reason("M refused busy apt-get\n"), CleanupReason::Busy);
        assert_eq!(reason("M refused absent\n"), CleanupReason::Absent);
        for broken in [
            "",
            "M before 5\nM after 5\nM code 1\n",
            "M before 5\nM after \nM code 0\n",
            "before 5\nafter 5\ncode 0\n",
        ] {
            assert_eq!(reason(broken), CleanupReason::Failed, "{broken:?}");
        }
    }

    /// Чего на сервере нет, того нет и в ответе, а ноль остаётся нулём.
    #[test]
    fn sizes_are_read_by_their_parts() {
        let read = |answer: &str| {
            let mut found = CleanupSizes {
                gap: None,
                journal_bytes: None,
                manager: String::new(),
                packages_bytes: None,
                containers: None,
                containers_closed: false,
                containers_detail: String::new(),
            };
            read_sizes(answer, "M", &mut found).map(|()| found)
        };
        let debian = read("M journal\n8\nM manager\napt\nM packages\n0\nM end\n").unwrap();
        assert_eq!(
            (debian.journal_bytes, debian.packages_bytes),
            (Some(8192), Some(0))
        );
        assert_eq!(debian.manager, "apt");
        let alpine = read("M manager\napk\nM end\n").unwrap();
        assert_eq!((alpine.journal_bytes, alpine.packages_bytes), (None, None));
        assert!(read("M journal\n8\n").is_none());
    }

    /// Слова Docker 29: у образов и у кэша они разные.
    #[test]
    fn freed_space_is_told_in_the_words_of_the_program() {
        assert_eq!(
            freed("Deleted Images:\ndeleted: sha256:aa\n\nTotal reclaimed space: 12.5MB\n")
                .as_deref(),
            Some("12.5MB")
        );
        assert_eq!(
            freed("ID\tRECLAIMABLE\tSIZE\nabc\ttrue\t49kB\nTotal:\t49.15kB\n").as_deref(),
            Some("49.15kB")
        );
        assert_eq!(freed("Total:\n"), None);
        assert_eq!(freed("sha256:aa\n"), None);
    }
}

#[cfg(test)]
mod live_tests;
