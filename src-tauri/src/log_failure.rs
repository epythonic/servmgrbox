//! Причина, по которой журнал не открыт.
//!
//! Причину назначает приложение по пробе до чтения. Сбой подключения сюда не
//! входит (`ssh::ConnectionFailure`), а конец начатого чтения — не отказ, а событие
//! (`models::SessionEnd`).

use crate::sudo::RootGap;
use serde::Serialize;

/// Почему журнала нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum LogReason {
    /// На сервере нет ни журнала systemd, ни `syslogd`, ни его файла.
    NoSystemLog,
    /// Нет Docker и Podman, или они не отвечают; их слова в `detail`.
    NoRuntime,
    /// Нет программы Compose для этой среды.
    NoCompose,
    /// Нет такого контейнера, проекта или файла.
    NotFound,
    /// Файл внутри контейнера, который не работает.
    NotRunning,
    /// В контейнере нет оболочки: прочитать файл в нём нечем.
    NoShell,
    /// Это папка, устройство или канал.
    NotAFile,
    /// Путь не абсолютный или в нём есть перевод строки.
    BadPath,
    /// Имя службы, контейнера или проекта не бывает таким.
    BadName,
    /// Читать может только root, а его нет; ответ sudo в `detail`.
    NeedsRoot,
    /// sudo просит пароль, а в подключении он не сохранён.
    PasswordMissing,
    /// sudo не принял сохранённый пароль.
    PasswordRejected,
    /// Чтение не началось; слова сервера в `detail`.
    NotStarted,
}

/// Отказ открыть журнал.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LogFailure {
    pub reason: LogReason,
    /// Слова сервера без изменений; пусто, если их нет.
    pub detail: String,
}

impl LogFailure {
    /// Отказ со словами сервера.
    pub(crate) fn new(reason: LogReason, detail: &str) -> Self {
        Self {
            reason,
            detail: detail.trim().to_string(),
        }
    }

    /// Отказ из-за того, что root недоступен.
    pub(crate) fn without_root(gap: RootGap) -> Self {
        match gap {
            RootGap::NeedsRoot(detail) => Self::new(LogReason::NeedsRoot, &detail),
            RootGap::PasswordMissing => Self::new(LogReason::PasswordMissing, ""),
            RootGap::PasswordRejected => Self::new(LogReason::PasswordRejected, ""),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = LogFailure::without_root(RootGap::NeedsRoot(" not in sudoers\n".to_string()));
        assert_eq!(failure.reason, LogReason::NeedsRoot);
        assert_eq!(failure.detail, "not in sudoers");
        assert_eq!(LogFailure::of(&failure.clone().into()), Some(&failure));
    }
}
