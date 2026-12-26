//! Причина, по которой туннель не сохранён, не запустился или остановился.
//!
//! Причину назначает приложение: по своей проверке, по коду ошибки системы или
//! libssh2, но не по тексту сервера. Интерфейс пишет объяснение на своём языке,
//! а сообщение системы или сервера показывает рядом как есть.

use crate::ssh::{sanitize_remote_message, ConnectionFailure, TUNNEL_FAILED};
use serde::{Deserialize, Serialize};

/// Почему туннелем нельзя пользоваться.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TunnelReason {
    /// Поле формы пустое.
    Empty,
    /// Порт не от 1 до 65535.
    BadPort,
    /// На адрес или имя компьютера текст не похож.
    BadHost,
    /// Прокси без пароля слушал бы не только этот компьютер.
    NotLoopback,
    /// Порт этого компьютера занят; адрес в `target`.
    PortBusy,
    /// Система не даёт слушать этот порт; адрес в `target`.
    PortForbidden,
    /// Такого адреса у этого компьютера нет; адрес в `target`.
    AddressUnknown,
    /// Слушать порт не удалось по другой причине.
    NotListening,
    /// Сервер отказался слушать порт: он занят или пересылка запрещена. Что из
    /// двух, sshd не говорит.
    RemoteRefused,
    /// Сервер открыл бы порт шире, чем просили (`GatewayPorts yes`).
    WiderThanAsked,
    /// Подключиться к серверу не удалось; подробности в `connection`.
    Connection,
    /// Связь с сервером потеряна.
    Lost,
    /// Без ответа пользователя не продолжить: изменился ключ сервера или
    /// заперты пароли.
    NeedsUser,
    /// Прежний запуск ещё не освободил порт.
    StillStopping,
    /// Причина известна только текстом из `detail`.
    Other,
}

/// Поле формы, к которому относится отказ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TunnelField {
    Name,
    BindHost,
    BindPort,
    TargetHost,
    TargetPort,
}

/// Отказ туннеля.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TunnelFailure {
    pub reason: TunnelReason,
    /// Поле, которое надо исправить; `None`, если дело не в форме.
    pub field: Option<TunnelField>,
    /// Адрес, на который указывает причина; пусто, если его нет.
    pub target: String,
    /// Сообщение системы или сервера без изменений; пусто, если его нет.
    pub detail: String,
    /// На каком шаге прервалось подключение к серверу.
    pub connection: Option<Box<ConnectionFailure>>,
}

impl TunnelFailure {
    /// Отказ, которому хватает причины.
    pub(crate) fn new(reason: TunnelReason) -> Self {
        Self {
            reason,
            field: None,
            target: String::new(),
            detail: String::new(),
            connection: None,
        }
    }

    /// Отказ из-за поля формы.
    pub(crate) fn field(reason: TunnelReason, field: TunnelField) -> Self {
        Self {
            field: Some(field),
            ..Self::new(reason)
        }
    }

    /// Отказ, относящийся к адресу, с сообщением системы или сервера.
    pub(crate) fn at(reason: TunnelReason, target: impl Into<String>, detail: &str) -> Self {
        Self {
            target: target.into(),
            detail: sanitize_remote_message(detail.trim()),
            ..Self::new(reason)
        }
    }

    /// Отказ по ошибке подключения к серверу.
    pub(crate) fn from_connection(error: &str) -> Self {
        match ConnectionFailure::parse(error) {
            Some(connection) => Self {
                connection: Some(Box::new(connection)),
                ..Self::new(TunnelReason::Connection)
            },
            None if crate::ssh::is_control_error(error) => Self::new(TunnelReason::NeedsUser),
            None => Self::at(TunnelReason::Other, "", error),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде отказ идёт по бэкенду.
    pub(crate) fn into_error(self) -> String {
        // Структура из строк и чисел всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{TUNNEL_FAILED}{payload}")
    }

    /// Читает отказ из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(TUNNEL_FAILED)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ доходит до интерфейса неизменным, а чужой текст им не становится.
    #[test]
    fn a_failure_survives_the_trip_and_other_text_is_not_one() {
        let failure = TunnelFailure::at(TunnelReason::PortBusy, "127.0.0.1:80", " in use\n");
        assert_eq!(failure.detail, "in use");
        assert_eq!(
            TunnelFailure::parse(&failure.clone().into_error()),
            Some(failure)
        );
        assert_eq!(TunnelFailure::parse("in use"), None);
        assert_eq!(TunnelFailure::parse("TUNNEL_FAILED:nonsense"), None);
    }

    /// Вопрос пользователю отличён от сбоя, а неизвестный текст остаётся текстом.
    #[test]
    fn a_connection_error_keeps_its_meaning() {
        let reason = |error: &str| TunnelFailure::from_connection(error).reason;
        assert_eq!(reason("HOST_KEY_UNKNOWN:{}"), TunnelReason::NeedsUser);
        assert_eq!(
            reason("MASTER_PASSWORD_REQUIRED:locked"),
            TunnelReason::NeedsUser
        );
        let other = TunnelFailure::from_connection("Bastion profiles contain a connection cycle");
        assert_eq!(other.reason, TunnelReason::Other);
        assert!(other.detail.contains("cycle"));
    }
}
