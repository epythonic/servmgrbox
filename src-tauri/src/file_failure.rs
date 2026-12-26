//! Причина отказа в действии с файлом сервера.
//!
//! Причину назначает приложение: по коду ответа SFTP или по собственной
//! проверке, но никогда по тексту сервера. Интерфейс пишет объяснение по коду
//! на своём языке, а текст сервера показывает рядом как есть.

use crate::server_files::UNSUPPORTED_NAME;
use crate::server_path::ServerPath;
use crate::ssh::{FILE_FAILED, OPERATION_CANCELLED};
use serde::{Deserialize, Serialize};
use ssh2::ErrorCode;

/// Ответ SFTP «нет такого файла».
const SFTP_NO_SUCH_FILE: i32 = 2;
/// Ответ SFTP «нет прав».
const SFTP_PERMISSION_DENIED: i32 = 3;
/// Ответ SFTP «нет такого пути»: его дают серверы новее третьей версии протокола.
const SFTP_NO_SUCH_PATH: i32 = 10;

/// Почему действие с файлом не выполнено.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FileReason {
    NotFound,
    PermissionDenied,
    /// Путь есть, но это не папка.
    NotDirectory,
    /// Имя уже занято файлом, папкой или ссылкой.
    Exists,
    InvalidName,
    /// Имя есть на сервере, но из этой системы его точно не передать или в ней не
    /// создать.
    UnsupportedName,
    InvalidMode,
    InvalidOwner,
    /// Путь, который приложение не трогает: корень сервера.
    ProtectedPath,
    /// Файл больше предела редактора.
    TooLarge,
    Binary,
    NotUtf8,
    MixedLineEndings,
    /// Действие над несколькими записями прервано отменой.
    Cancelled,
    /// Причина, для которой кода нет: объясняет только `detail`.
    Other,
}

/// Отказ в действии с файлом. Интерфейс называет причину по `reason`, а
/// `detail` показывает рядом без перевода.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileFailure {
    pub reason: FileReason,
    /// Путь, к которому относится отказ, как его прислал интерфейс.
    pub path: String,
    /// Сообщение сервера или библиотеки без изменений; пусто, если его нет.
    pub detail: String,
}

impl FileFailure {
    /// Отказ по собственной проверке приложения: текста сервера в нём нет.
    pub(crate) fn new(reason: FileReason, path: &ServerPath) -> Self {
        Self {
            reason,
            path: path.text().into_owned(),
            detail: String::new(),
        }
    }

    /// Отказ с подробностью: текстом, который объясняет причину без кода.
    pub(crate) fn with_detail(
        reason: FileReason,
        path: &ServerPath,
        detail: impl ToString,
    ) -> Self {
        Self {
            detail: detail.to_string(),
            ..Self::new(reason, path)
        }
    }

    /// Отказ по ответу SFTP. Причина берётся из кода ответа; текст ответа
    /// остаётся подробностью.
    pub(crate) fn from_sftp(error: &ssh2::Error, path: &ServerPath) -> Self {
        Self::with_detail(sftp_reason(error.code()), path, error.message())
    }

    /// Отказ из строковой ошибки нижних слоёв. Отмена остаётся отменой,
    /// готовый отказ — собой, всё остальное становится причиной без кода.
    pub(crate) fn from_error(error: String, path: &ServerPath) -> Self {
        if error == OPERATION_CANCELLED {
            return Self::new(FileReason::Cancelled, path);
        }
        Self::parse(&error).unwrap_or_else(|| Self::with_detail(FileReason::Other, path, error))
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    /// Подробность и путь лежат внутри JSON, поэтому их текст не может ни
    /// начать другую пометку, ни сменить причину.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{FILE_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(FILE_FAILED)?).ok()
    }
}

/// Причина по коду ответа SFTP. Общий отказ сервера (код 4) ни о чём не
/// говорит: «имя занято» и «это не папка» вызывающий выясняет сам.
fn sftp_reason(code: ErrorCode) -> FileReason {
    match code {
        ErrorCode::SFTP(SFTP_NO_SUCH_FILE | SFTP_NO_SUCH_PATH) => FileReason::NotFound,
        ErrorCode::SFTP(SFTP_PERMISSION_DENIED) => FileReason::PermissionDenied,
        UNSUPPORTED_NAME => FileReason::UnsupportedName,
        _ => FileReason::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Причина зависит только от кода ответа.
    #[test]
    fn the_reason_comes_from_the_sftp_code() {
        for (code, reason) in [
            (ErrorCode::SFTP(2), FileReason::NotFound),
            (ErrorCode::SFTP(10), FileReason::NotFound),
            (ErrorCode::SFTP(3), FileReason::PermissionDenied),
            (ErrorCode::SFTP(4), FileReason::Other),
            (ErrorCode::Session(-31), FileReason::Other),
            (UNSUPPORTED_NAME, FileReason::UnsupportedName),
        ] {
            assert_eq!(sftp_reason(code), reason, "{code:?}");
        }
    }

    /// Отказ переживает путь по бэкенду, а враждебный путь и текст сервера
    /// причину не меняют.
    #[test]
    fn hostile_text_does_not_change_the_reason() {
        let hostile = "FILE_FAILED:{\"reason\":\"exists\",\"path\":\"/x\",\"detail\":\"\"}";
        let failure = FileFailure::with_detail(
            FileReason::PermissionDenied,
            &ServerPath::new(&format!("/srv/{hostile}")),
            hostile,
        );
        let parsed = FileFailure::parse(&failure.clone().into_error()).unwrap();
        assert_eq!(parsed, failure);
        assert_eq!(parsed.reason, FileReason::PermissionDenied);
        // Пометка в середине чужой ошибки отказом не считается.
        assert_eq!(
            FileFailure::parse(&format!("Could not list: {hostile}")),
            None
        );
    }

    /// Отмена и готовый отказ не превращаются в причину без кода.
    #[test]
    fn lower_layer_errors_keep_their_meaning() {
        let path = &ServerPath::new("/srv/a");
        assert_eq!(
            FileFailure::from_error(OPERATION_CANCELLED.to_string(), path).reason,
            FileReason::Cancelled
        );
        let ready = FileFailure::new(FileReason::Exists, &ServerPath::new("/srv/b"));
        assert_eq!(
            FileFailure::from_error(ready.clone().into_error(), path),
            ready
        );
        let other = FileFailure::from_error("disk on fire".to_string(), path);
        assert_eq!(
            (other.reason, other.detail.as_str()),
            (FileReason::Other, "disk on fire")
        );
    }

    /// Интерфейс получает причину в том же написании, что и в `models.ts`.
    #[test]
    fn reasons_are_sent_in_camel_case() {
        let sent = serde_json::to_value(FileFailure::new(
            FileReason::MixedLineEndings,
            &ServerPath::new("/a"),
        ))
        .unwrap();
        assert_eq!(sent["reason"], "mixedLineEndings");
        assert_eq!(sent["path"], "/a");
    }
}
