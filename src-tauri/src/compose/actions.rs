//! Действия с проектом Compose и с одной его службой.
//!
//! Действие выполняется не больше одного раза, с правами, выясненными заранее.
//! Служба, пересоздание которой пользователю не показали, его останавливает.

use super::profile::{changes, definitions};
use super::projects::RunningProject;
use super::session::{program_message, Call, Found, Prepared, Session};
use crate::app_error::Refusal;
use crate::compose::{
    ComposeAction, ComposeActionRequest, ComposeChanges, ComposeOutcome, ComposeTarget,
};
use crate::compose_failure::{ComposeFailure, ComposeReason};
use crate::compose_target::compose_command;
use crate::models::ServerProfile;
use crate::ssh::{quote_shell, with_long_work_client, ExecOutput, SshClient, LONG_COMMAND_TIMEOUT};
use crate::storage::Store;
use crate::AppError;
use std::time::Duration;

/// Сколько ждать после запуска, прежде чем прочитать состояние: служба, которой
/// не хватило настройки, падает в первые доли секунды, а программа об этом не
/// сообщает.
const SETTLE: Duration = Duration::from_secs(1);
/// Больше копий одной службы приложение не запускает: лишний ноль в поле не
/// должен занять весь сервер.
const MAX_REPLICAS: u32 = 100;

/// Выполняет действие и возвращает, чем оно кончилось.
///
/// Идёт по соединению для долгой работы: сборка и загрузка образов молчат
/// минутами. Служба, которая сразу завершилась, — не ошибка действия:
/// интерфейс видит её по состоянию.
pub fn run_action(
    store: &Store,
    server_id: &str,
    request: &ComposeActionRequest,
    operation_id: Option<&str>,
) -> Result<ComposeOutcome, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        perform(client, profile, store, request)
    })
}

/// То же на уже взятом соединении.
pub(super) fn perform(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    request: &ComposeActionRequest,
) -> Result<ComposeOutcome, AppError> {
    let plan = plan(request)?;
    let mut session = Session::open(client, profile, store)?;
    let found = session.find(&request.target)?;
    let output = match &plan {
        Plan::Containers { verb, service } => {
            let command = container_command(&session, &found, verb, service)?;
            let as_root = session.runtime.as_root;
            session.run(as_root, &command, LONG_COMMAND_TIMEOUT)?
        }
        Plan::Project { arguments } => {
            let call = choose_call(&mut session, request, &found)?;
            let command = compose_command(call.program, &call.source, arguments);
            session.run(call.as_root, &command, LONG_COMMAND_TIMEOUT)?
        }
    };
    finish(&mut session, request, &output)
}

/// Чем выполняется действие.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    /// Командой Compose для всего проекта.
    Project { arguments: String },
    /// Командой Docker или Podman по контейнерам одной службы. Сам Compose
    /// вместе со службой запустил бы и те, от которых она зависит.
    Containers { verb: &'static str, service: String },
}

/// Отказ по значению, которое приложение не отправляет.
fn invalid(value: &str) -> AppError {
    ComposeFailure::new(ComposeReason::InvalidInput, value).into()
}

/// Годится ли имя службы: буквы, цифры и `_.-`, первой стоит буква или цифра.
fn is_service(name: &str) -> bool {
    name.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "_.-".contains(ch))
}

/// Проверяет просьбу и решает, чем её выполнить.
fn plan(request: &ComposeActionRequest) -> Result<Plan, AppError> {
    let project = |arguments: &str| {
        Ok(Plan::Project {
            arguments: arguments.to_string(),
        })
    };
    let Some(service) = request.service.as_deref() else {
        return match request.action {
            ComposeAction::Up => project("up -d"),
            ComposeAction::Rebuild => project("up -d --build"),
            ComposeAction::Pull => project("pull"),
            ComposeAction::Start => project("start"),
            ComposeAction::Stop => project("stop"),
            ComposeAction::Restart => project("restart"),
            // Тома остаются: ни `-v`, ни `--rmi` не передаются никогда.
            ComposeAction::Down => project("down"),
            ComposeAction::Scale => Err(invalid("")),
        };
    };
    if !is_service(service) {
        return Err(invalid(service));
    }
    let containers = |verb| {
        Ok(Plan::Containers {
            verb,
            service: service.to_string(),
        })
    };
    match request.action {
        ComposeAction::Start => containers("start"),
        ComposeAction::Stop => containers("stop"),
        ComposeAction::Restart => containers("restart"),
        ComposeAction::Scale => {
            let count = request.replicas.unwrap_or(0);
            if !(1..=MAX_REPLICAS).contains(&count) {
                return Err(invalid(&count.to_string()));
            }
            // Имя службы стоит и в конце: без него запустились бы остальные.
            project(&format!(
                "up -d --no-deps --scale {} {}",
                quote_shell(&format!("{service}={count}")),
                quote_shell(service)
            ))
        }
        ComposeAction::Up | ComposeAction::Rebuild | ComposeAction::Pull | ComposeAction::Down => {
            Err(invalid(service))
        }
    }
}

/// Команда для контейнеров одной службы. Их нет — отказ `NotFound`.
fn container_command(
    session: &Session<'_>,
    found: &Found,
    verb: &str,
    service: &str,
) -> Result<String, AppError> {
    let replicas = found.running.iter().flat_map(|item| &item.replicas);
    let ids = replicas
        .filter(|item| item.service == service)
        .map(|item| quote_shell(&item.container.id))
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return Err(ComposeFailure::new(ComposeReason::NotFound, service).into());
    }
    Ok(format!(
        "{} {verb} -- {}",
        session.runtime.program,
        ids.join(" ")
    ))
}

/// Как назвать проект программе. Запущенный проект с испорченным или
/// пропавшим файлом можно остановить, запустить и удалить по имени, если
/// программа это умеет; остальным действиям нужны его файлы.
fn choose_call(
    session: &mut Session<'_>,
    request: &ComposeActionRequest,
    found: &Found,
) -> Result<Call, AppError> {
    let prepared = match session.prepare(found) {
        Ok(prepared) => prepared,
        Err(error) => {
            session.client.check_cancelled()?;
            let without_files = matches!(
                request.action,
                ComposeAction::Start
                    | ComposeAction::Stop
                    | ComposeAction::Restart
                    | ComposeAction::Down
            );
            let ComposeTarget::Known { name } = &request.target else {
                return Err(error);
            };
            return match without_files.then(|| session.by_name(name)) {
                Some(call) => call?.ok_or(error),
                None => Err(error),
            };
        }
    };
    // Пересборка применяет файлы так же, как `up`.
    if matches!(
        request.action,
        ComposeAction::Up | ComposeAction::Rebuild | ComposeAction::Scale
    ) {
        check_consent(session, request, found, &prepared)?;
    }
    Ok(prepared.call)
}

/// Сверяет, что изменится, с тем, на что согласился пользователь. Файл могли
/// изменить после вопроса.
fn check_consent(
    session: &mut Session<'_>,
    request: &ComposeActionRequest,
    found: &Found,
    prepared: &Prepared,
) -> Result<(), AppError> {
    let replicas = found
        .running
        .as_ref()
        .map_or(&[][..], |item| &item.replicas);
    if replicas.is_empty() {
        return Ok(());
    }
    let (_, services) = definitions(prepared)?;
    let changes = changes(session, prepared, &services, replicas)?;
    if is_agreed(&changes, request) {
        return Ok(());
    }
    let name = prepared.call.source.name.clone().unwrap_or_default();
    Err(ComposeFailure {
        changes: Some(Box::new(changes)),
        ..ComposeFailure::new(ComposeReason::Changed, &name)
    }
    .into())
}

/// Относится ли согласие к этим изменениям. Показанный список нельзя сверить,
/// если теперь его не получить: согласия на неизвестное не было.
fn is_agreed(changes: &ComposeChanges, request: &ComposeActionRequest) -> bool {
    (changes.predictable || !request.foretold) && unexpected(changes, request).is_empty()
}

/// Службы, которые действие заденет без согласия. Смена числа копий относится
/// к одной службе, и число копий пользователь назвал сам.
fn unexpected<'a>(changes: &'a ComposeChanges, request: &ComposeActionRequest) -> Vec<&'a str> {
    let reduced = changes
        .reduced
        .iter()
        .filter(|_| request.action != ComposeAction::Scale);
    changes
        .recreated
        .iter()
        .chain(reduced)
        .filter(|service| request.service.as_ref().is_none_or(|only| only == *service))
        .filter(|service| !request.agreed.contains(service))
        .map(String::as_str)
        .collect()
}

/// Читает состояние после действия и складывает итог. Сбой этого чтения — не
/// сбой действия: названное неудачей, его выполнили бы второй раз.
fn finish(
    session: &mut Session<'_>,
    request: &ComposeActionRequest,
    output: &ExecOutput,
) -> Result<ComposeOutcome, AppError> {
    let done = output.exit_code == 0;
    if done
        && !matches!(
            request.action,
            ComposeAction::Stop | ComposeAction::Down | ComposeAction::Pull
        )
    {
        std::thread::sleep(SETTLE);
    }
    let after = read_after(session, &request.target);
    if done {
        return Ok(match after {
            Ok(Some(running)) => ComposeOutcome::Present {
                project: Box::new(running.project),
            },
            Ok(None) => ComposeOutcome::Gone,
            // Показывают слова сервера, а не название причины.
            Err(error) => ComposeOutcome::Unknown {
                detail: ComposeFailure::of(&error)
                    .map_or_else(|| error.to_string(), |failure| failure.detail.clone()),
            },
        });
    }
    let target = match &request.target {
        ComposeTarget::Known { name } => name,
        ComposeTarget::File { path } => path,
    };
    Err(ComposeFailure {
        project: after
            .ok()
            .flatten()
            .map(|running| Box::new(running.project)),
        ..ComposeFailure::with_detail(ComposeReason::Failed, target, program_message(output))
    }
    .into())
}

/// Проект после действия: запущенный — по имени, новый — по папке.
fn read_after(
    session: &mut Session<'_>,
    target: &ComposeTarget,
) -> Result<Option<RunningProject>, AppError> {
    match target {
        ComposeTarget::Known { name } => session.project(name),
        ComposeTarget::File { path } => {
            let directory = path
                .rsplit_once('/')
                .map_or("/", |(directory, _)| directory);
            session.project_in(if directory.is_empty() { "/" } else { directory })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Просьба о действии с проектом `shop`.
    fn request(action: ComposeAction, service: Option<&str>) -> ComposeActionRequest {
        ComposeActionRequest {
            target: ComposeTarget::Known {
                name: "shop".to_string(),
            },
            action,
            service: service.map(str::to_string),
            replicas: None,
            agreed: Vec::new(),
            foretold: false,
        }
    }

    /// Действие с одной службой не идёт через Compose, а число копий называет
    /// службу дважды; тома не удаляются никогда.
    #[test]
    fn an_action_on_a_service_names_only_it() {
        let project = |action| match plan(&request(action, None)) {
            Ok(Plan::Project { arguments }) => arguments,
            other => panic!("{other:?}"),
        };
        assert_eq!(project(ComposeAction::Up), "up -d");
        assert_eq!(project(ComposeAction::Down), "down");
        for action in [
            ComposeAction::Start,
            ComposeAction::Stop,
            ComposeAction::Restart,
        ] {
            assert!(matches!(
                plan(&request(action, Some("web"))),
                Ok(Plan::Containers { service, .. }) if service == "web"
            ));
        }
        let mut scale = request(ComposeAction::Scale, Some("web"));
        scale.replicas = Some(3);
        assert_eq!(
            plan(&scale),
            Ok(Plan::Project {
                arguments: format!(
                    "up -d --no-deps --scale {} {}",
                    quote_shell("web=3"),
                    quote_shell("web")
                )
            })
        );
    }

    /// Чужие значения до сервера не доходят.
    #[test]
    fn wrong_values_are_refused() {
        let mut none = request(ComposeAction::Scale, Some("web"));
        none.replicas = Some(0);
        let mut many = none.clone();
        many.replicas = Some(1000);
        for wrong in [
            none,
            many,
            request(ComposeAction::Scale, None),
            request(ComposeAction::Down, Some("web")),
            request(ComposeAction::Stop, Some("--all")),
            request(ComposeAction::Stop, Some("a b")),
            request(ComposeAction::Stop, Some("")),
        ] {
            let error = plan(&wrong).unwrap_err();
            let failure = ComposeFailure::of(&error).unwrap();
            assert_eq!(failure.reason, ComposeReason::InvalidInput);
        }
    }

    /// Согласие относится к тем службам, которые показали.
    #[test]
    fn only_the_agreed_services_may_be_recreated() {
        let changes = ComposeChanges {
            recreated: vec!["db".to_string(), "web".to_string()],
            reduced: vec!["cache".to_string()],
            predictable: true,
            ..ComposeChanges::default()
        };
        let mut up = request(ComposeAction::Up, None);
        assert_eq!(unexpected(&changes, &up), ["db", "web", "cache"]);
        up.agreed = vec!["web".to_string(), "cache".to_string()];
        assert_eq!(unexpected(&changes, &up), ["db"]);
        let scale = request(ComposeAction::Scale, Some("web"));
        assert_eq!(unexpected(&changes, &scale), ["web"]);
        let other = request(ComposeAction::Scale, Some("cache"));
        assert!(unexpected(&changes, &other).is_empty());
        let rebuild = request(ComposeAction::Rebuild, None);
        assert_eq!(unexpected(&changes, &rebuild), ["db", "web", "cache"]);
    }

    /// Согласие на точный список не годится, если список теперь не получить, а
    /// согласие на предупреждение — годится.
    #[test]
    fn a_consent_to_a_list_needs_the_list() {
        let unknown = ComposeChanges::default();
        let mut up = request(ComposeAction::Up, None);
        assert!(is_agreed(&unknown, &up));
        up.foretold = true;
        assert!(!is_agreed(&unknown, &up));
    }

    /// Причина стоит в конце сообщения и не теряется, а слова программы
    /// причину отказа не подменяют.
    #[test]
    fn the_end_of_a_long_message_is_kept() {
        let mut stderr = "step\n".repeat(200);
        stderr.push_str("{\"reason\":\"notFound\"} failed to solve");
        let text = program_message(&ExecOutput {
            stdout: String::new(),
            stderr,
            exit_code: 1,
            truncated: false,
        });
        assert_eq!(text.lines().count(), 40);
        assert!(text.ends_with("failed to solve"), "{text}");
        let error = AppError::from(ComposeFailure::with_detail(
            ComposeReason::Failed,
            "shop",
            text,
        ));
        let failure = ComposeFailure::of(&error).unwrap();
        assert_eq!(failure.reason, ComposeReason::Failed);
    }
}
