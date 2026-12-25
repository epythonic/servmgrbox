//! Причина отказа в чтении или изменении учётных записей и групп.
//!
//! Причину назначает приложение: по своей проверке или по слову, которое
//! напечатал его скрипт, но не по тексту программ сервера. Интерфейс пишет
//! объяснение на своём языке, а ответ программы показывает рядом как есть.

use crate::ssh::{sanitize_remote_message, ExecOutput, ACCOUNT_FAILED};
use crate::sudo::RootGap;
use serde::{Deserialize, Serialize};

/// Почему действие с учётной записью или группой не выполнено. Имена вариантов
/// в camelCase — те же слова, которыми отказывают скрипты `account_*.sh`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum AccountReason {
    /// Изменять записи может только root, а прав нет; слова sudo в `detail`.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Такое имя приложение новой записи или группе не даёт.
    BadName,
    NameTaken,
    /// Вместе с пользователем создаётся группа с тем же именем, а она уже есть.
    GroupNameTaken,
    /// Домашний каталог — не полный путь.
    BadHome,
    HomeExists,
    /// Папки, в которой должен появиться домашний каталог, нет.
    HomeParentMissing,
    /// Оболочка — не полный путь.
    BadShell,
    /// Программы по этому пути нет.
    ShellMissing,
    /// Эта оболочка не дала бы войти самому пользователю соединения.
    OwnShell,
    /// Пароль пустой или содержит перевод строки.
    BadPassword,
    GroupMissing,
    /// UID или GID равен нулю.
    IsRoot,
    /// Это пользователь, под которым открыто соединение.
    IsActive,
    /// Системная запись: её удаляют вместе с пакетом.
    IsSystem,
    /// Запись или группа не из местных файлов сервера.
    IsNetwork,
    /// У пользователя есть работающие процессы.
    Busy,
    /// Группа основная для пользователей из `target`.
    PrimaryGroup,
    /// Эта группа даёт права администратора пользователю соединения.
    AdminGroup,
    /// На сервере нет программы из `target`.
    ToolMissing,
    /// На сервере уже не то, что было показано. Ничего не изменено.
    Changed,
    /// Программа ответила без ошибки, но изменения в прочитанном заново нет.
    NotApplied,
    /// Программа сервера отказала; её ответ в `detail`.
    Rejected,
    /// Скрипт не запустился; ничего не изменено.
    NotStarted,
}

/// Отказ в действии с учётной записью или группой.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountFailure {
    pub reason: AccountReason,
    /// То, на что указывает причина: имя, путь, программа.
    pub target: String,
    /// Ответ сервера без изменений; пусто, если его нет.
    pub detail: String,
}

impl AccountFailure {
    /// Отказ с тем, к чему он относится, и ответом сервера.
    pub(crate) fn about(reason: AccountReason, target: impl Into<String>, detail: &str) -> Self {
        Self {
            reason,
            target: target.into(),
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Отказ из-за того, что root недоступен.
    pub(crate) fn from_gap(gap: RootGap) -> Self {
        match gap {
            RootGap::NeedsRoot(detail) => Self::about(AccountReason::NeedsRoot, "", &detail),
            RootGap::PasswordMissing => Self::about(AccountReason::PasswordMissing, "", ""),
            RootGap::PasswordRejected => Self::about(AccountReason::PasswordRejected, "", ""),
        }
    }

    /// Причина, по которой отказал скрипт. `name` — запись, о которой шла речь.
    pub(crate) fn from_script(output: &ExecOutput, name: &str) -> Self {
        let refused = output
            .stdout
            .lines()
            .find_map(|line| line.strip_prefix("refused "))
            .and_then(|line| {
                let (word, target) = line.split_once(' ').unwrap_or((line, ""));
                let reason = serde_json::from_value(serde_json::Value::from(word)).ok()?;
                Some((reason, target))
            });
        match (output.exit_code, refused) {
            (10 | 11, _) => Self::about(AccountReason::Changed, name, ""),
            (_, Some((reason, target))) => Self::about(reason, target, &output.stderr),
            (126 | 127, _) => Self::about(AccountReason::NotStarted, name, &output.stderr),
            _ => Self::about(AccountReason::Rejected, name, &output.stderr),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду. Всё
    /// остальное лежит внутри JSON и сменить причину не может.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{ACCOUNT_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(ACCOUNT_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ скрипта.
    fn answer(exit_code: i32, stdout: &str, stderr: &str) -> ExecOutput {
        ExecOutput {
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            exit_code,
        }
    }

    /// Слово скрипта становится причиной, а цель с пробелом не обрезается.
    #[test]
    fn a_word_of_the_script_becomes_the_reason() {
        let failure = AccountFailure::from_script(
            &answer(12, "refused homeExists /home/a b\n", "ACCOUNT_FAILED:x\n"),
            "ann",
        );
        assert_eq!(
            (
                failure.reason,
                failure.target.as_str(),
                failure.detail.as_str()
            ),
            (AccountReason::HomeExists, "/home/a b", "x")
        );
        for (code, stdout, reason) in [
            (10, "", AccountReason::Changed),
            (11, "", AccountReason::Changed),
            (12, "refused unheard-of x", AccountReason::Rejected),
            (127, "", AccountReason::NotStarted),
            (1, "", AccountReason::Rejected),
        ] {
            let failure = AccountFailure::from_script(&answer(code, stdout, ""), "ann");
            assert_eq!(
                (failure.reason, failure.target.as_str()),
                (reason, "ann"),
                "{code}"
            );
        }
    }

    /// Каждое слово, которым отказывают скрипты, приложению знакомо.
    #[test]
    fn every_refusal_of_the_scripts_is_known() {
        let scripts = [
            include_str!("scripts/account_create.sh"),
            include_str!("scripts/account_change.sh"),
            include_str!("scripts/account_delete.sh"),
            include_str!("scripts/account_groups.sh"),
        ];
        let mut found = 0;
        for line in scripts.iter().flat_map(|script| script.lines()) {
            if line.trim_start().starts_with('#') || line.contains("refuse()") {
                continue;
            }
            for call in line.split("refuse ").skip(1) {
                let word: String = call.chars().take_while(char::is_ascii_alphabetic).collect();
                let reason: Result<AccountReason, _> =
                    serde_json::from_value(serde_json::Value::from(word.as_str()));
                assert!(reason.is_ok(), "{line}");
                found += 1;
            }
        }
        assert!(found > 30, "{found}");
    }

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = AccountFailure::about(AccountReason::Rejected, "ann", " no \n");
        assert_eq!(
            AccountFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(AccountFailure::parse("useradd: no"), None);
        assert_eq!(AccountFailure::parse("ACCOUNT_FAILED:nonsense"), None);
    }

    /// Недоступность root называется своей причиной.
    #[test]
    fn a_missing_root_names_its_reason() {
        for (gap, reason) in [
            (
                RootGap::NeedsRoot("no".to_string()),
                AccountReason::NeedsRoot,
            ),
            (RootGap::PasswordMissing, AccountReason::PasswordMissing),
            (RootGap::PasswordRejected, AccountReason::PasswordRejected),
        ] {
            assert_eq!(AccountFailure::from_gap(gap).reason, reason);
        }
    }
}
