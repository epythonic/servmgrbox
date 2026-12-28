//! Действия с контейнерами, образами, томами и сетями.
//!
//! Действие выполняется не больше одного раза, а причина отказа берётся из
//! чтения до или после него: код выхода у Docker почти всегда 1, а текст мог
//! напечатать сам контейнер.

use super::lists::{names, runtime_of};
use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::container_items::container_on;
use crate::container_items::{Container, ContainerState};
use crate::container_runtime;
use crate::containers::{ContainerAction, ContainerOutcome, ResourceKind};
use crate::models::ServerProfile;
use crate::ssh::{
    command_error, quote_shell, with_long_work_client, ContainerRuntime, ExecOutput, SshClient,
    COMMAND_TIMEOUT, LONG_COMMAND_TIMEOUT,
};
use crate::storage::Store;
use crate::AppError;
use std::time::Duration;

/// Сколько ждать после запуска, прежде чем прочитать состояние: программа,
/// которой не хватило настройки, падает в первые доли секунды, а команда
/// запуска об этом не узнаёт.
const SETTLE: Duration = Duration::from_secs(1);
/// Самое длинное имя, которое уходит на сервер.
const MAX_NAME_LENGTH: usize = 512;

/// Отказ по значению, которое приложение не отправляет.
pub(super) fn invalid(value: &str) -> AppError {
    ContainerFailure::new(ContainerReason::InvalidInput, value).into()
}

/// Проверяет имя или идентификатор контейнера и имя нового ресурса: буквы,
/// цифры и `_.-`, первой стоит буква или цифра.
pub(super) fn check_name(name: &str) -> Result<(), AppError> {
    let known = |ch: char| ch.is_ascii_alphanumeric() || "_.-".contains(ch);
    if name.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && name.chars().all(known)
        && name.len() <= MAX_NAME_LENGTH
    {
        Ok(())
    } else {
        Err(invalid(name))
    }
}

/// Проверяет имя образа: к знакам имени добавляются адрес реестра, метка и
/// отпечаток.
pub(super) fn check_image(image: &str) -> Result<(), AppError> {
    let plain = image.replace(['/', ':', '@'], "a");
    check_name(&plain).map_err(|_| invalid(image))
}

/// Проверяет имя ресурса, который уже есть на сервере. У сети оно бывает
/// почти любым, поэтому отклоняется только то, что команда прочла бы иначе.
pub(super) fn check_existing(kind: ResourceKind, name: &str) -> Result<(), AppError> {
    match kind {
        ResourceKind::Container => check_name(name),
        ResourceKind::Image => check_image(name),
        ResourceKind::Volume | ResourceKind::Network
            if name.trim().is_empty()
                || name.starts_with('-')
                || name.chars().any(char::is_control)
                || name.len() > MAX_NAME_LENGTH =>
        {
            Err(invalid(name))
        }
        ResourceKind::Volume | ResourceKind::Network => Ok(()),
    }
}

/// Подкоманда программы для вида ресурса.
pub(super) fn noun(kind: ResourceKind) -> &'static str {
    match kind {
        ResourceKind::Container => "container",
        ResourceKind::Image => "image",
        ResourceKind::Volume => "volume",
        ResourceKind::Network => "network",
    }
}

/// Сервер и среда контейнеров, с которыми идёт действие.
pub(super) struct Session<'a> {
    pub client: &'a mut SshClient,
    pub profile: &'a ServerProfile,
    pub store: &'a Store,
    pub runtime: ContainerRuntime,
}

impl<'a> Session<'a> {
    /// Находит среду контейнеров на уже взятом соединении.
    pub(super) fn open(
        client: &'a mut SshClient,
        profile: &'a ServerProfile,
        store: &'a Store,
    ) -> Result<Self, AppError> {
        let runtime = runtime_of(client)?;
        Ok(Self {
            client,
            profile,
            store,
            runtime,
        })
    }

    /// Выполняет подкоманду программы один раз и ждёт её молча до пяти минут:
    /// образ качается, а контейнер останавливается столько, сколько ему
    /// отведено.
    pub(super) fn run(&mut self, arguments: &str) -> Result<ExecOutput, AppError> {
        self.run_within(arguments, LONG_COMMAND_TIMEOUT)
    }

    /// Выполняет подкоманду программы один раз с этим сроком молчания.
    fn run_within(&mut self, arguments: &str, idle: Duration) -> Result<ExecOutput, AppError> {
        self.client.check_cancelled()?;
        let command = format!("{} {arguments}", self.runtime.program);
        container_runtime::run(
            self.client,
            self.profile,
            self.store,
            &self.runtime,
            &command,
            None,
            idle,
        )
    }

    /// Контейнер по имени или идентификатору; `None` — его нет.
    pub(super) fn container(&mut self, target: &str) -> Result<Option<Container>, AppError> {
        container_on(self.client, self.profile, self.store, &self.runtime, target)
    }

    /// Чем кончилось выполненное действие. Сбой этого чтения — не сбой
    /// действия: названное неудачей, его выполнили бы второй раз.
    fn outcome(&mut self, target: &str) -> ContainerOutcome {
        match self.container(target) {
            Ok(Some(container)) => ContainerOutcome::Present {
                container: Box::new(container),
            },
            Ok(None) => ContainerOutcome::Gone,
            Err(error) => ContainerOutcome::Unknown {
                detail: error.to_string(),
            },
        }
    }

    /// То же после запуска: даёт программе в контейнере время упасть.
    pub(super) fn settled(&mut self, target: &str) -> ContainerOutcome {
        std::thread::sleep(SETTLE);
        self.outcome(target)
    }

    /// Есть ли ресурс с таким именем.
    fn exists(&mut self, kind: ResourceKind, name: &str) -> Result<bool, AppError> {
        let known = names(self.client, self.profile, self.store, &self.runtime, kind)?;
        Ok(known.contains(name))
    }

    /// Пользуется ли ресурсом какой-нибудь контейнер. Не узнать — не значит
    /// «нет», поэтому сбой чтения оставляет причину неназванной.
    fn used(&mut self, kind: ResourceKind, name: &str) -> bool {
        let filter = match kind {
            ResourceKind::Image => "ancestor",
            ResourceKind::Volume => "volume",
            ResourceKind::Network => "network",
            ResourceKind::Container => return false,
        };
        let arguments = format!(
            "ps -a -q --filter {}",
            quote_shell(&format!("{filter}={name}"))
        );
        self.run_within(&arguments, COMMAND_TIMEOUT)
            .is_ok_and(|output| output.exit_code == 0 && !output.stdout.trim().is_empty())
    }
}

/// Работает ли контейнер в том или ином виде: удалить его без остановки
/// программа не даёт.
fn is_alive(container: &Container) -> bool {
    matches!(
        container.state,
        ContainerState::Running | ContainerState::Restarting | ContainerState::Paused
    )
}

/// Выполняет действие с контейнером, один раз, и возвращает, чем оно
/// кончилось.
///
/// Идёт по соединению для долгой работы. Запущенный контейнер, который сразу
/// завершился, — не ошибка: так кончается разовая задача. Интерфейс видит это
/// по состоянию.
pub fn run_container_action(
    store: &Store,
    server_id: &str,
    container: &str,
    action: ContainerAction,
    operation_id: Option<&str>,
) -> Result<ContainerOutcome, AppError> {
    check_name(container)?;
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let mut session = Session::open(client, profile, store)?;
        if session.container(container)?.is_none() {
            return Err(ContainerFailure::new(ContainerReason::NotFound, container).into());
        }
        let verb = match action {
            ContainerAction::Start => "start",
            ContainerAction::Stop => "stop",
            ContainerAction::Restart => "restart",
            ContainerAction::Pause => "pause",
            ContainerAction::Unpause => "unpause",
            ContainerAction::Remove => "rm",
        };
        let output = session.run(&format!("{verb} -- {}", quote_shell(container)))?;
        if output.exit_code == 0 {
            return Ok(match action {
                ContainerAction::Start | ContainerAction::Restart => session.settled(container),
                _ => session.outcome(container),
            });
        }
        let after = session.container(container);
        let reason = match &after {
            Ok(None) => ContainerReason::NotFound,
            Ok(Some(after)) if action == ContainerAction::Remove && is_alive(after) => {
                ContainerReason::InUse
            }
            _ => ContainerReason::Failed,
        };
        Err(ContainerFailure {
            detail: command_error(&output),
            container: after.ok().flatten().map(Box::new),
            ..ContainerFailure::new(reason, container)
        }
        .into())
    })
}

/// Удаляет образ, том или сеть. Образ удаляется по `имя:метка`: остальные его
/// метки остаются. Контейнеры удаляет `run_container_action`.
pub fn remove_resource(
    store: &Store,
    server_id: &str,
    kind: ResourceKind,
    name: &str,
    operation_id: Option<&str>,
) -> Result<(), AppError> {
    check_existing(kind, name)?;
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let mut session = Session::open(client, profile, store)?;
        let output = session.run(&format!("{} rm -- {}", noun(kind), quote_shell(name)))?;
        if output.exit_code == 0 {
            return Ok(());
        }
        let reason = match session.exists(kind, name) {
            Ok(false) => ContainerReason::NotFound,
            _ if session.used(kind, name) => ContainerReason::InUse,
            _ => ContainerReason::Failed,
        };
        Err(ContainerFailure {
            detail: command_error(&output),
            ..ContainerFailure::new(reason, name)
        }
        .into())
    })
}

/// Создаёт том или сеть. Занятое имя проверяется заранее: `volume create` на
/// него отвечает успехом и ничего не создаёт.
pub fn create_resource(
    store: &Store,
    server_id: &str,
    kind: ResourceKind,
    name: &str,
    operation_id: Option<&str>,
) -> Result<(), AppError> {
    check_name(name)?;
    if !matches!(kind, ResourceKind::Volume | ResourceKind::Network) {
        return Err("Only volumes and networks are created by name".into());
    }
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let mut session = Session::open(client, profile, store)?;
        if session.exists(kind, name)? {
            return Err(ContainerFailure::new(ContainerReason::NameTaken, name).into());
        }
        let output = session.run(&format!("{} create -- {}", noun(kind), quote_shell(name)))?;
        finished(&output, name)
    })
}

/// Скачивает образ. На медленном канале команда может молчать минутами.
pub fn pull_image(
    store: &Store,
    server_id: &str,
    image: &str,
    operation_id: Option<&str>,
) -> Result<(), AppError> {
    check_image(image)?;
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let mut session = Session::open(client, profile, store)?;
        let output = session.run(&format!("pull -- {}", quote_shell(image)))?;
        finished(&output, image)
    })
}

/// Успех по коду выхода; иначе отказ с сообщением программы.
fn finished(output: &ExecOutput, target: &str) -> Result<(), AppError> {
    if output.exit_code == 0 {
        return Ok(());
    }
    Err(ContainerFailure {
        detail: command_error(output),
        ..ContainerFailure::new(ContainerReason::Failed, target)
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Имя, которое команда прочла бы как параметр или разделила, не уходит.
    #[test]
    fn names_are_checked_before_the_server() {
        for name in ["web", "shop-db_1.old", "0a"] {
            assert_eq!(check_name(name), Ok(()), "{name}");
        }
        for name in ["", "-f", ".x", "a b", "a;id", "a\nb", "имя"] {
            let failure = ContainerFailure::of(&check_name(name).unwrap_err())
                .cloned()
                .unwrap();
            assert_eq!(
                (failure.reason, failure.target.as_str()),
                (ContainerReason::InvalidInput, name)
            );
        }
        assert!(check_name(&"a".repeat(MAX_NAME_LENGTH + 1)).is_err());
        for image in ["alpine", "ghcr.io:443/a/b:1.2", "a@sha256:00ff"] {
            assert_eq!(check_image(image), Ok(()), "{image}");
        }
        assert!(check_image("--privileged").is_err());
        assert!(check_image("a b").is_err());
        assert!(check_existing(ResourceKind::Network, "My net").is_ok());
        assert!(check_existing(ResourceKind::Network, "-f").is_err());
        assert!(check_existing(ResourceKind::Volume, " ").is_err());
    }

    /// Причину назначает приложение: чужой отказ, записанный в тексте
    /// программы, её не подменяет и остаётся в подробности текстом.
    #[test]
    fn the_text_of_the_program_cannot_change_the_reason() {
        let forged = AppError::from(ContainerFailure::new(ContainerReason::NotFound, "x"));
        let said = format!("docker: {}", serde_json::to_string(&forged).unwrap());
        let output = ExecOutput {
            stdout: String::new(),
            stderr: said.clone(),
            exit_code: 1,
            truncated: false,
        };
        let error = finished(&output, "web").unwrap_err();
        let failure = ContainerFailure::of(&error).unwrap();
        assert_eq!(failure.reason, ContainerReason::Failed);
        assert_eq!(failure.detail, said);
    }
}
