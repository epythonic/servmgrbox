//! Ошибка бэкенда: один тип на всём пути от соединения до интерфейса.
//!
//! Вид ошибки назначает само приложение, поэтому текст, который пришёл с
//! сервера, не может ни стать отменой, ни вызвать вопрос о ключе или пароле: он
//! остаётся содержимым `Message` или подробностью отказа. Интерфейс узнаёт вид
//! по полю `kind`; пара к этому типу — `AppError` в `models.ts`.

use crate::account_failure::AccountFailure;
use crate::cleanup_failure::CleanupFailure;
use crate::command_failure::CommandFailure;
use crate::compose_failure::ComposeFailure;
use crate::container_failure::ContainerFailure;
use crate::credential_failure::CredentialFailure;
use crate::cron_failure::CronFailure;
use crate::file_failure::FileFailure;
use crate::firewall_failure::FirewallFailure;
use crate::key_failure::KeyFailure;
use crate::key_login_failure::KeyLoginFailure;
use crate::log_failure::LogFailure;
use crate::package_failure::PackageFailure;
use crate::power_failure::PowerFailure;
use crate::process_failure::ProcessFailure;
use crate::security_failure::SecurityFailure;
use crate::server_failure::ServerFailure;
use crate::server_list_failure::ServerListFailure;
use crate::services::ServiceFailure;
use crate::ssh::ConnectionFailure;
use crate::terminal_failure::TerminalFailure;
use crate::tunnel_failure::TunnelFailure;
use serde::Serialize;
use std::fmt;

/// Почему действие не выполнено. Крупные причины лежат в `Box`, чтобы редкая
/// ошибка не увеличивала ответ каждой функции.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum AppError {
    /// Причина, для которой вида нет; текст на английском, для разработчика.
    Message {
        message: String,
    },
    /// Операция отменена до того, как что-либо изменила на сервере.
    Cancelled {
        message: &'static str,
    },
    /// Внутри команды случилась паника. Что она успела сделать, неизвестно.
    Crashed {
        message: &'static str,
    },
    /// Хранилище паролей заперто: нужен мастер-пароль.
    MasterPasswordRequired {
        message: &'static str,
    },
    /// Хранилища ещё нет: мастер-пароль предстоит придумать.
    MasterPasswordSetupRequired {
        message: &'static str,
    },
    /// Мастер-пароль не подошёл, или файл хранилища испорчен.
    MasterPasswordInvalid {
        message: &'static str,
    },
    /// Чтение шло без человека, а заново к серверу без него не подключиться.
    /// Вопроса интерфейс по этой ошибке не задаёт.
    NeedsPerson {
        message: &'static str,
    },
    /// Сервер встречен впервые: доверять ли его ключу, решает пользователь.
    HostKeyUnknown(Box<UnknownHostKey>),
    /// Ключ сервера не совпал с записанным.
    HostKeyMismatch(Box<ChangedHostKey>),
    /// На сервере уже есть файлы с такими именами.
    UploadConflict {
        /// Первые из совпавших путей.
        paths: Vec<String>,
        /// Сколько их всего.
        count: usize,
    },
    ConnectionFailed(Box<ConnectionFailure>),
    FileFailed(Box<FileFailure>),
    ServiceFailed(Box<ServiceFailure>),
    ContainerFailed(Box<ContainerFailure>),
    ComposeFailed(Box<ComposeFailure>),
    CronFailed(Box<CronFailure>),
    KeyFailed(Box<KeyFailure>),
    KeyLoginFailed(Box<KeyLoginFailure>),
    FirewallFailed(Box<FirewallFailure>),
    AccountFailed(Box<AccountFailure>),
    PackageFailed(Box<PackageFailure>),
    TunnelFailed(Box<TunnelFailure>),
    CommandFailed(Box<CommandFailure>),
    ProcessFailed(Box<ProcessFailure>),
    PowerFailed(Box<PowerFailure>),
    CleanupFailed(Box<CleanupFailure>),
    SecurityFailed(Box<SecurityFailure>),
    TerminalFailed(Box<TerminalFailure>),
    LogFailed(Box<LogFailure>),
    ServerFailed(Box<ServerFailure>),
    CredentialFailed(Box<CredentialFailure>),
    ServerListFailed(Box<ServerListFailure>),
}

/// Ключ сервера, которого нет в `known_hosts`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UnknownHostKey {
    /// Чей ключ: сервера или промежуточного. Интерфейсу хватает адреса.
    #[serde(skip)]
    pub server_id: String,
    pub host: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
}

/// Ключ сервера, который не совпал с записанным в `known_hosts`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChangedHostKey {
    /// Чей ключ: сервера или промежуточного. Интерфейсу хватает адреса.
    #[serde(skip)]
    pub server_id: String,
    pub host: String,
    pub port: u16,
    pub key_type: String,
    pub old_fingerprints: Vec<String>,
    pub new_fingerprint: String,
}

impl AppError {
    /// Отмена операции.
    pub(crate) const CANCELLED: Self = Self::Cancelled {
        message: "Operation cancelled",
    };
    /// Хранилище паролей заперто.
    pub(crate) const VAULT_LOCKED: Self = Self::MasterPasswordRequired {
        message: "Unlock the credential vault to continue.",
    };
    /// Хранилища паролей ещё нет.
    pub(crate) const VAULT_MISSING: Self = Self::MasterPasswordSetupRequired {
        message: "Create a master password to protect saved credentials.",
    };
    /// Мастер-пароль не подошёл, или файл хранилища испорчен: шифр этого не
    /// различает.
    pub(crate) const VAULT_PASSWORD_REJECTED: Self = Self::MasterPasswordInvalid {
        message: "The master password is incorrect or the vault is damaged.",
    };

    /// Чтению без человека не хватило его ответа.
    pub(crate) const NEEDS_PERSON: Self = Self::NeedsPerson {
        message: "The server cannot be reached again without the user",
    };

    /// Отменил ли операцию пользователь.
    pub(crate) fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled { .. })
    }

    /// Нужен ли для продолжения мастер-пароль.
    pub(crate) fn needs_master_password(&self) -> bool {
        matches!(
            self,
            Self::MasterPasswordRequired { .. }
                | Self::MasterPasswordSetupRequired { .. }
                | Self::MasterPasswordInvalid { .. }
        )
    }

    /// Ответить на эту ошибку может только человек: интерфейс задал бы вопрос о
    /// мастер-пароле или о ключе сервера.
    pub(crate) fn is_question(&self) -> bool {
        self.needs_master_password()
            || matches!(self, Self::HostKeyUnknown(_) | Self::HostKeyMismatch(_))
    }

    /// Назначило ли причину само приложение. Такую ошибку передают дальше как
    /// есть: по ней интерфейс задаёт вопрос или называет причину. Любая другая —
    /// только текст, к которому можно добавить своё.
    pub(crate) fn is_decided(&self) -> bool {
        !matches!(self, Self::Message { .. })
    }
}

#[cfg(test)]
impl AppError {
    /// Вопрос о ключе сервера, встреченного впервые: для тестов, которым важен
    /// вид ошибки, а не сам ключ.
    pub(crate) fn unknown_key_of(server_id: &str) -> Self {
        Self::HostKeyUnknown(Box::new(UnknownHostKey {
            server_id: server_id.to_string(),
            host: "192.0.2.1".to_string(),
            port: 22,
            key_type: "Ed25519".to_string(),
            fingerprint: "SHA256:first".to_string(),
        }))
    }

    /// Вопрос о ключе сервера, который не совпал с записанным: для тестов.
    pub(crate) fn changed_key_of(server_id: &str) -> Self {
        Self::HostKeyMismatch(Box::new(ChangedHostKey {
            server_id: server_id.to_string(),
            host: "192.0.2.1".to_string(),
            port: 22,
            key_type: "Ed25519".to_string(),
            old_fingerprints: vec!["SHA256:first".to_string()],
            new_fingerprint: "SHA256:second".to_string(),
        }))
    }
}

impl From<String> for AppError {
    fn from(message: String) -> Self {
        Self::Message { message }
    }
}

impl From<&str> for AppError {
    fn from(message: &str) -> Self {
        Self::from(message.to_string())
    }
}

/// Отказ раздела, который можно узнать в общей ошибке.
pub(crate) trait Refusal: Sized {
    /// Этот отказ, если ошибка — он.
    fn of(error: &AppError) -> Option<&Self>;
}

/// Связывает отказы разделов с их видами ошибки.
macro_rules! refusals {
    ($($kind:ident: $refusal:ident),+ $(,)?) => {
        $(
            impl From<$refusal> for AppError {
                fn from(refusal: $refusal) -> Self {
                    Self::$kind(Box::new(refusal))
                }
            }

            impl Refusal for $refusal {
                fn of(error: &AppError) -> Option<&Self> {
                    match error {
                        AppError::$kind(refusal) => Some(refusal),
                        _ => None,
                    }
                }
            }
        )+

        /// Ошибка одной строкой: для мест, где она хранится текстом, и для
        /// сообщений об отказе в тестах.
        impl fmt::Display for AppError {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    Self::Message { message } => formatter.write_str(message),
                    Self::Cancelled { message }
                    | Self::Crashed { message }
                    | Self::NeedsPerson { message }
                    | Self::MasterPasswordRequired { message }
                    | Self::MasterPasswordSetupRequired { message }
                    | Self::MasterPasswordInvalid { message } => formatter.write_str(message),
                    Self::HostKeyUnknown(key) => {
                        write!(formatter, "The host key of {} is not known yet", key.host)
                    }
                    Self::HostKeyMismatch(key) => {
                        write!(formatter, "The host key of {} has changed", key.host)
                    }
                    Self::UploadConflict { count, .. } => {
                        write!(formatter, "{count} files already exist on the server")
                    }
                    Self::ConnectionFailed(failure) => formatter.write_str(&failure.message),
                    $(Self::$kind(refusal) => {
                        write!(formatter, "{:?}", refusal.reason)?;
                        if refusal.detail.is_empty() {
                            return Ok(());
                        }
                        write!(formatter, ": {}", refusal.detail)
                    })+
                }
            }
        }
    };
}

refusals! {
    FileFailed: FileFailure,
    ServiceFailed: ServiceFailure,
    ContainerFailed: ContainerFailure,
    ComposeFailed: ComposeFailure,
    CronFailed: CronFailure,
    KeyFailed: KeyFailure,
    KeyLoginFailed: KeyLoginFailure,
    FirewallFailed: FirewallFailure,
    AccountFailed: AccountFailure,
    PackageFailed: PackageFailure,
    TunnelFailed: TunnelFailure,
    CommandFailed: CommandFailure,
    ProcessFailed: ProcessFailure,
    PowerFailed: PowerFailure,
    CleanupFailed: CleanupFailure,
    SecurityFailed: SecurityFailure,
    TerminalFailed: TerminalFailure,
    LogFailed: LogFailure,
    ServerFailed: ServerFailure,
    CredentialFailed: CredentialFailure,
    ServerListFailed: ServerListFailure,
}

impl From<ConnectionFailure> for AppError {
    fn from(failure: ConnectionFailure) -> Self {
        Self::ConnectionFailed(Box::new(failure))
    }
}

impl Refusal for ConnectionFailure {
    fn of(error: &AppError) -> Option<&Self> {
        match error {
            AppError::ConnectionFailed(failure) => Some(failure),
            _ => None,
        }
    }
}

impl std::error::Error for AppError {}

#[cfg(test)]
mod wire_tests;
