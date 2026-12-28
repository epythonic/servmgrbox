//! Сервер глазами раздела: кто подключён, доступен ли root и запуск
//! изменяющих скриптов.

use super::SCRIPT_TIMEOUT;
use crate::account_failure::AccountFailure;
use crate::accounts::AccountOutcome;
use crate::app_error::Refusal;
use crate::models::ServerProfile;
use crate::ssh::{ensure_not_cancelled, quote_shell, ExecOutput, SshClient};
use crate::storage::Store;
use crate::sudo::{root_gap, run_root_script, run_root_script_with_data};
use crate::AppError;

/// Имя, UID и группы пользователя соединения. `id -Gn` завершается с ошибкой,
/// если одну из групп уже удалили; имена остальных она всё равно печатает.
const ACTIVE: &str = r#"name=$(id -un); echo "$name"; id -u; id -Gn "$name" || true"#;

/// Пользователь, под которым открыто соединение.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ActiveUser {
    pub name: String,
    pub uid: u32,
    /// Группы по базе сервера, а не сеанса: с ними придёт следующее соединение.
    pub groups: Vec<String>,
}

impl ActiveUser {
    /// Та же ли это запись: под одним UID бывает несколько имён.
    pub(super) fn is(&self, name: &str, uid: u32) -> bool {
        self.name == name || self.uid == uid
    }
}

/// Разбирает имя, UID и группы, каждое со своей строки; строк с группами
/// бывает несколько.
pub(super) fn parse_active_user<'a>(
    mut lines: impl Iterator<Item = &'a str>,
) -> Option<ActiveUser> {
    Some(ActiveUser {
        name: lines.next()?.trim().to_string(),
        uid: lines.next()?.trim().parse().ok()?,
        groups: lines
            .flat_map(str::split_whitespace)
            .map(str::to_string)
            .collect(),
    })
}

/// Чем кончился запуск изменяющего скрипта.
pub(super) enum Change {
    /// Скрипт сделал своё дело целиком (код 0) или частично (код 13).
    Made(ExecOutput),
    /// Связь прервалась после запуска: что сделано, неизвестно.
    Lost(AppError),
}

/// Сервер, на котором меняются записи.
pub(super) struct Server<'a> {
    pub client: &'a mut SshClient,
    pub profile: &'a ServerProfile,
    pub store: &'a Store,
}

impl Server<'_> {
    /// Узнаёт у сервера, кто открыл соединение: имени из профиля мало, потому
    /// что под одним UID может быть несколько имён.
    pub(super) fn active(&mut self) -> Result<ActiveUser, AppError> {
        // Оболочка входа бывает csh, а она не понимает `$(…)`.
        let output = self
            .client
            .exec_ok(&format!("sh -c {}", quote_shell(ACTIVE)))?;
        parse_active_user(output.lines())
            .ok_or_else(|| "The server did not say who this connection belongs to".into())
    }

    /// Последнее, что проверяется до изменения: root доступен, операцию не
    /// отменили. Дальше отмена ничего не прерывает, и чтение после изменения
    /// тоже: иначе она скрыла бы его исход.
    pub(super) fn begin(&mut self) -> Result<(), AppError> {
        if let Some(gap) = root_gap(self.client, self.profile, self.store)? {
            return Err(AccountFailure::from_gap(gap).into());
        }
        ensure_not_cancelled(self.client.cancellation_token().as_ref())?;
        self.client.mark_committed();
        self.client.clear_cancellation();
        Ok(())
    }

    /// Запускает изменяющий скрипт от root; `name` — о ком он. Отказ скрипта —
    /// ошибка с причиной.
    pub(super) fn change(
        &mut self,
        script: &str,
        arguments: &[&str],
        name: &str,
    ) -> Result<Change, AppError> {
        let answer = run_root_script(
            self.client,
            self.profile,
            self.store,
            script,
            arguments,
            SCRIPT_TIMEOUT,
        );
        judge(answer, name)
    }

    /// То же, но скрипт читает `data` со своего stdin.
    pub(super) fn change_with_data(
        &mut self,
        script: &str,
        arguments: &[&str],
        data: &[u8],
        name: &str,
    ) -> Result<Change, AppError> {
        let answer = run_root_script_with_data(
            self.client,
            self.profile,
            self.store,
            script,
            arguments,
            data,
            SCRIPT_TIMEOUT,
        );
        judge(answer, name)
    }
}

/// Переводит ответ скрипта: коды 0 и 13 — сделано, прочие — отказ.
fn judge(answer: Result<ExecOutput, AppError>, name: &str) -> Result<Change, AppError> {
    match answer {
        Ok(output) if matches!(output.exit_code, 0 | 13) => Ok(Change::Made(output)),
        Ok(output) => Err(AccountFailure::from_script(&output, name).into()),
        Err(reason) => Ok(Change::Lost(reason)),
    }
}

/// Исход, когда начатое изменение не удалось проверить или вернуть. Из отказа
/// с причиной берётся ответ сервера: служебная запись пользователю не нужна.
pub(super) fn unverified(reason: &AppError) -> AccountOutcome {
    let detail = AccountFailure::of(reason)
        .map_or_else(|| reason.to_string(), |failure| failure.detail.clone());
    AccountOutcome::Unverified { detail }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Служебная запись отказа до пользователя не доходит.
    #[test]
    fn an_unknown_outcome_shows_only_the_answer_of_the_server() {
        let refused =
            AccountFailure::about(crate::account_failure::AccountReason::Rejected, "ann", "no");
        for (reason, detail) in [(AppError::from(refused), "no"), ("gone".into(), "gone")] {
            let wanted = AccountOutcome::Unverified {
                detail: detail.to_string(),
            };
            assert_eq!(unverified(&reason), wanted);
        }
    }

    /// Группы собираются со всех строк; без UID ответа нет.
    #[test]
    fn the_active_user_is_parsed() {
        let text = "alice\n1000\nalice docker\nalice sudo\n";
        let user = parse_active_user(text.lines()).unwrap();
        assert_eq!((user.name.as_str(), user.uid), ("alice", 1000));
        assert_eq!(user.groups, ["alice", "docker", "alice", "sudo"]);
        assert!(user.is("alias", 1000) && user.is("alice", 1) && !user.is("bob", 1001));
        assert_eq!(parse_active_user("alice\n".lines()), None);
    }
}
