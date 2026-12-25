//! Причина отказа в чтении или изменении пакетов.
//!
//! Причину назначает приложение: по своей проверке плана или по слову, которое
//! напечатал его скрипт, но не по тексту менеджера пакетов. Интерфейс пишет
//! объяснение на своём языке, а ответ сервера показывает рядом как есть.

use crate::ssh::{sanitize_remote_message, ExecOutput, PACKAGE_FAILED};
use crate::sudo::RootGap;
use serde::{Deserialize, Serialize};

/// Почему чтение или изменение пакетов не выполнено. Имена вариантов в
/// camelCase — те же слова, которыми отказывают скрипты `package_*.sh`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PackageReason {
    /// Изменять пакеты может только root, а прав нет; слова sudo в `detail`.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Менеджер пакетов сервера (`names`) не поддерживается; пусто — его нет.
    Unsupported,
    /// С пакетами работает другая программа; она в `names`, если известна.
    Busy,
    /// Прошлая установка оборвана: сначала её надо довести до конца.
    Interrupted,
    /// План стал другим, чем был показан. Ничего не изменено.
    Changed,
    /// Такого имени у пакета быть не может.
    BadName,
    /// Такого пакета в репозиториях или среди установленных нет.
    NotFound,
    /// Пакет удержан администратором на своей версии.
    Held,
    /// Пакет нужен тем, кто в `names`, и менеджер его не удаляет.
    Needed,
    /// Изменение удалило бы пакеты из `names`, без которых на сервер не
    /// попасть или он не работает.
    Protected,
    /// План удаляет пакеты, хотя такое изменение удалять не должно.
    WouldRemove,
    /// На диске меньше места, чем нужно скачать.
    NoSpace,
    /// Менеджер не продолжает, пока не прочитаны все репозитории.
    ListsUnavailable,
    /// Менеджер отказал; его ответ в `detail`.
    Rejected,
}

/// Отказ в чтении или изменении пакетов.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PackageFailure {
    pub reason: PackageReason,
    /// Имена, на которые указывает причина: пакеты или программа.
    pub names: Vec<String>,
    /// Ответ сервера без изменений; пусто, если его нет.
    pub detail: String,
}

impl PackageFailure {
    /// Отказ с именами, к которым он относится, и ответом сервера.
    pub(crate) fn about(reason: PackageReason, names: Vec<String>, detail: &str) -> Self {
        Self {
            reason,
            names: names
                .iter()
                .map(|name| sanitize_remote_message(name))
                .collect(),
            detail: sanitize_remote_message(detail.trim()),
        }
    }

    /// Отказ об одном пакете, без ответа сервера.
    pub(crate) fn of(reason: PackageReason, name: &str) -> Self {
        Self::about(reason, vec![name.to_string()], "")
    }

    /// Отказ из-за того, что root недоступен.
    pub(crate) fn from_gap(gap: RootGap) -> Self {
        let (reason, detail) = match gap {
            RootGap::NeedsRoot(detail) => (PackageReason::NeedsRoot, detail),
            RootGap::PasswordMissing => (PackageReason::PasswordMissing, String::new()),
            RootGap::PasswordRejected => (PackageReason::PasswordRejected, String::new()),
        };
        Self::about(reason, Vec::new(), &detail)
    }

    /// Причина, по которой отказал скрипт (код 12), или общий отказ с ответом
    /// сервера.
    pub(crate) fn from_script(output: &ExecOutput) -> Self {
        let refused = output
            .stdout
            .lines()
            .find_map(|line| line.strip_prefix("refused "))
            .filter(|_| output.exit_code == 12)
            .and_then(|line| {
                let (word, name) = line.split_once(' ').unwrap_or((line, ""));
                let reason = serde_json::from_value(serde_json::Value::from(word)).ok()?;
                let names = Some(name.trim().to_string()).filter(|name| !name.is_empty());
                Some((reason, names.into_iter().collect()))
            });
        match refused {
            Some((reason, names)) => Self::about(reason, names, &output.stderr),
            None => Self::about(PackageReason::Rejected, Vec::new(), &output.stderr),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду. Всё
    /// остальное лежит внутри JSON и сменить причину не может.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{PACKAGE_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(PACKAGE_FAILED)?).ok()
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

    /// Слово скрипта становится причиной; без него и с другим кодом причина
    /// общая.
    #[test]
    fn a_word_of_the_script_becomes_the_reason() {
        for (code, stdout, reason, names) in [
            (
                12,
                "refused busy apt-get\n",
                PackageReason::Busy,
                vec!["apt-get"],
            ),
            (12, "refused busy \n", PackageReason::Busy, vec![]),
            (
                12,
                "refused interrupted \n",
                PackageReason::Interrupted,
                vec![],
            ),
            (
                12,
                "refused unheard-of x\n",
                PackageReason::Rejected,
                vec![],
            ),
            (0, "refused busy x\n", PackageReason::Rejected, vec![]),
        ] {
            let failure = PackageFailure::from_script(&answer(code, stdout, ""));
            assert_eq!(failure.reason, reason, "{stdout}");
            assert_eq!(failure.names, names, "{stdout}");
        }
    }

    /// Каждое слово, которым отказывают скрипты, приложению знакомо.
    #[test]
    fn every_refusal_of_the_scripts_is_known() {
        let scripts = [
            include_str!("scripts/package_change.sh"),
            include_str!("scripts/package_refresh.sh"),
        ];
        let mut found = 0;
        for line in scripts.iter().flat_map(|script| script.lines()) {
            if line.trim_start().starts_with('#') || line.contains("refuse()") {
                continue;
            }
            for call in line.split("refuse ").skip(1) {
                let word: String = call.chars().take_while(char::is_ascii_alphabetic).collect();
                let reason: Result<PackageReason, _> =
                    serde_json::from_value(serde_json::Value::from(word.as_str()));
                assert!(reason.is_ok(), "{line}");
                found += 1;
            }
        }
        assert!(scripts[1].contains("refused busy"));
        assert!(found >= 3, "{found}");
    }

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = PackageFailure::about(
            PackageReason::Needed,
            vec!["nginx".to_string()],
            " PACKAGE_FAILED:no \n",
        );
        assert_eq!(failure.detail, "no");
        assert_eq!(
            PackageFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(PackageFailure::parse("E: no"), None);
        assert_eq!(PackageFailure::parse("PACKAGE_FAILED:nonsense"), None);
    }

    /// Недоступность root называется своей причиной.
    #[test]
    fn a_missing_root_names_its_reason() {
        for (gap, reason) in [
            (
                RootGap::NeedsRoot("no".to_string()),
                PackageReason::NeedsRoot,
            ),
            (RootGap::PasswordMissing, PackageReason::PasswordMissing),
            (RootGap::PasswordRejected, PackageReason::PasswordRejected),
        ] {
            assert_eq!(PackageFailure::from_gap(gap).reason, reason);
        }
    }
}
