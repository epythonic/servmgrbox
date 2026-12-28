//! Соединение с сервером по SSH. Здесь само соединение ([`SshClient`]) и то, чем
//! пользуются разделы; как оно открывается, держится и выполняет команды, знают
//! модули внутри.

use self::connect::Greeted;
use crate::server_files::ServerFiles;
use crate::AppError;
use ssh2::{Channel, Session};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::time::Duration;

mod bastion;
mod capabilities;
mod connect;
pub(crate) mod exchange;
mod exec;
mod failure;
mod host_key;
mod login;
mod operations;
mod pool;
mod shell;
pub(crate) mod visit;

pub(crate) use self::capabilities::{detect_capabilities, ServerCapabilities};
pub(crate) use self::connect::ensure_login_secrets;
pub(crate) use self::exec::{
    command_error, is_permission_error, is_permission_message, ExecOutput, Limits, LiveStep,
    RawOutput, COMMAND_TIMEOUT, DEFAULT_OUTPUT_LIMIT, LONG_COMMAND_TIMEOUT,
};
pub(crate) use self::failure::{ConnectionFailure, ConnectionStep};
#[cfg(test)]
pub(crate) use self::failure::{LoginAttempt, LoginKind};
pub(crate) use self::host_key::{accept_host_key, replace_host_key};
pub(crate) use self::login::expand_path;
pub(crate) use self::operations::{
    cancel_operation, operation_running_since, Cancellation, Operation,
};
pub(crate) use self::pool::{
    disconnect_server, profile_key, with_client, with_command_client, with_long_work_client,
};
pub(crate) use self::shell::{
    quote_all, quote_shell, script_command, validate_unit_name, POSIX_SHELL,
};

/// Как часто напоминать серверу о соединении, по которому ничего не идёт.
pub(crate) const KEEPALIVE_INTERVAL_SECONDS: u32 = 15;

/// Среда контейнеров на сервере и права, с которыми она доступна.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContainerRuntime {
    /// `docker` или `podman`.
    pub program: String,
    /// Пользователю соединения доступ закрыт, команды идут от root.
    pub as_root: bool,
}

/// Соединение с сервером, вход на котором выполнен.
pub struct SshClient {
    session: Session,
    /// Сокет сеанса: через него соединение закрывается сразу.
    socket: TcpStream,
    /// Адрес, с которым соединён этот компьютер: сервера или первого из
    /// промежуточных.
    address: SocketAddr,
    cancellation: Cancellation,
    capabilities: Option<ServerCapabilities>,
    /// Docker или Podman и права, с которыми он доступен.
    container_runtime: Option<ContainerRuntime>,
    /// Маска прав пользователя на сервере; запрашивается один раз за
    /// соединение.
    umask: Option<u32>,
    /// Текущая операция начала замену, которую нельзя отменить. Пока флаг
    /// стоит, `with_client` возвращает её настоящий результат.
    committed: bool,
}

impl SshClient {
    /// Соединение, на котором только что вошли: о сервере ещё ничего не узнано.
    fn new(greeted: Greeted) -> Self {
        Self {
            session: greeted.session,
            socket: greeted.socket,
            address: greeted.address,
            cancellation: Cancellation::default(),
            capabilities: None,
            container_runtime: None,
            umask: None,
            committed: false,
        }
    }

    /// Подключается напрямую к одноразовому тестовому серверу, без хранилища
    /// профилей и `known_hosts`. Только для тестов, которые идут против
    /// `scripts/alpine-ssh-test-servers.sh`.
    #[cfg(test)]
    pub(crate) fn connect_for_tests(
        address: &str,
        user: &str,
        password: &str,
    ) -> Result<Self, AppError> {
        // Сроки нужны тестам, которые проверяют закрытый файрволом порт:
        // без них попытка соединения висела бы до срока операционной системы.
        let address: std::net::SocketAddr = address.parse().map_err(|_| "bad address")?;
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
            .map_err(|error| error.to_string())?;
        let mut session = Session::new().map_err(|error| error.to_string())?;
        let socket = stream.try_clone().map_err(|error| error.to_string())?;
        session.set_tcp_stream(stream);
        session.set_timeout(8_000);
        session.handshake().map_err(|error| error.to_string())?;
        session
            .userauth_password(user, password)
            .map_err(|error| error.to_string())?;
        session.set_timeout(0);
        Ok(Self::new(Greeted {
            session,
            socket,
            address,
        }))
    }

    /// Связывает команды соединения с отменой операции.
    fn set_cancellation(&mut self, cancellation: Cancellation) {
        self.cancellation = cancellation;
    }

    /// Отвязывает соединение от отмены операции. Нужно и операции, которая
    /// начала менять сервер: отмена не должна прервать чтение, по которому
    /// узнаётся, что изменилось.
    pub(crate) fn clear_cancellation(&mut self) {
        self.cancellation = Cancellation::default();
    }

    /// Ошибка «отменено», если операцию попросили прекратить.
    pub(crate) fn check_cancelled(&self) -> Result<(), AppError> {
        self.cancellation.check()
    }

    /// Просьба об отмене текущей операции — для работы, которая следит за ней сама.
    pub(crate) fn cancellation_token(&self) -> Cancellation {
        self.cancellation.clone()
    }

    /// Приветствие сервера: `SSH-2.0-OpenSSH_9.2p1 Debian-2`.
    pub(crate) fn server_banner(&self) -> Option<String> {
        self.session.banner().map(str::to_string)
    }

    /// Среда контейнеров, найденная в этом соединении раньше.
    pub(crate) fn container_runtime(&self) -> Option<&ContainerRuntime> {
        self.container_runtime.as_ref()
    }

    /// Запоминает среду контейнеров на время соединения; `None` заставляет
    /// следующее действие искать её заново.
    pub(crate) fn remember_container_runtime(&mut self, runtime: Option<ContainerRuntime>) {
        self.container_runtime = runtime;
    }

    /// Осталось ли соединение после неудачной работы: вход в силе и связь есть.
    fn connection_is_usable(&mut self) -> bool {
        if !self.session.authenticated() {
            return false;
        }
        self.remind().is_ok()
    }

    /// Напоминает серверу о соединении, если по нему давно ничего не шло. Ошибка —
    /// связи уже нет.
    fn remind(&mut self) -> Result<(), AppError> {
        match self.session.keepalive_send() {
            Err(error) if error.code() != exchange::SSH_WOULD_BLOCK => {
                Err(format!("The connection does not answer: {error}").into())
            }
            _ => Ok(()),
        }
    }

    /// Маска прав (umask) подключённого пользователя. Команда `umask` есть и
    /// в `sh`, и в `csh`; обе печатают восьмеричное число.
    pub(crate) fn umask(&mut self) -> Result<u32, AppError> {
        if let Some(umask) = self.umask {
            return Ok(umask);
        }
        let printed = self.exec_ok("umask")?;
        let umask = parse_umask(&printed)
            .ok_or_else(|| "The server did not report its umask".to_string())?;
        self.umask = Some(umask);
        Ok(umask)
    }

    /// Отмечает, что операция начала замену, которую нельзя отменить.
    pub(crate) fn mark_committed(&mut self) {
        self.committed = true;
    }

    /// Снимает отметку о начатой замене и сообщает, стояла ли она.
    pub(crate) fn take_committed(&mut self) -> bool {
        std::mem::take(&mut self.committed)
    }

    /// Открывает канал для одной команды или оболочки.
    pub(crate) fn open_channel(&mut self) -> Result<Channel, AppError> {
        self.session
            .channel_session()
            .map_err(|error| format!("Could not open SSH terminal channel: {error}").into())
    }

    /// Открывает канал к адресу, до которого идти от этого сервера.
    pub(crate) fn direct_tcpip(&mut self, host: &str, port: u16) -> Result<Channel, AppError> {
        self.session
            .channel_direct_tcpip(host, port, None)
            .map_err(|error| format!("Could not open forwarded SSH channel: {error}").into())
    }

    /// Открывает доступ к файлам сервера.
    pub(crate) fn sftp(&self) -> Result<ServerFiles, AppError> {
        self.session
            .sftp()
            .map(ServerFiles::new)
            .map_err(|error| format!("Could not open SFTP subsystem: {error}").into())
    }

    /// Просит для канала терминал такого размера.
    pub(crate) fn request_pty(channel: &mut Channel, cols: u32, rows: u32) -> Result<(), AppError> {
        channel
            .request_pty("xterm-256color", None, Some((cols, rows, 0, 0)))
            .map_err(|error| format!("Could not allocate a remote terminal: {error}").into())
    }

    /// Сама сессия: нужна тем, кто держит соединение долго (терминал, журнал,
    /// туннель).
    pub(crate) fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    /// Дальше сессия не ждёт: чтение и запись отвечают сразу.
    pub(crate) fn set_nonblocking(&mut self) {
        // Сам поток TCP остаётся блокирующим. Переключение режима у копии
        // потока может оставить транспорт libssh2 неблокирующим после команды,
        // и тогда подсистема SFTP позже не запускается надёжно.
        self.session.set_blocking(false);
    }

    /// Дальше сессия снова ждёт ответа сервера.
    fn set_blocking(&mut self) {
        self.session.set_blocking(true);
    }

    /// Прощается с сервером и закрывает соединение, ничего не дожидаясь. Без этого
    /// libssh2 ждала бы конца команд, которые остались на сервере после отмены.
    pub(crate) fn disconnect(&self) {
        self.session.set_blocking(false);
        let _ = self
            .session
            .disconnect(None, "Disconnected by servmgrbox", None);
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

/// Сколько ждать сервер на каждом шаге, пока сессия ждёт.
fn set_patience(session: &Session, patience: Duration) {
    let milliseconds = u32::try_from(patience.as_millis()).unwrap_or(u32::MAX);
    session.set_timeout(milliseconds);
}

/// Разбирает вывод команды `umask`: восьмеричное число вроде `0022` или `22`.
fn parse_umask(printed: &str) -> Option<u32> {
    let digits = printed.trim();
    if digits.is_empty() || digits.len() > 4 {
        return None;
    }
    u32::from_str_radix(digits, 8)
        .ok()
        .filter(|umask| *umask <= 0o777)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `umask` печатает восьмеричное число; всё остальное отвергается.
    #[test]
    fn umask_output_is_read_as_octal() {
        assert_eq!(parse_umask("0022\n"), Some(0o022));
        assert_eq!(parse_umask("22\n"), Some(0o022));
        assert_eq!(parse_umask("077"), Some(0o077));
        assert_eq!(parse_umask("0"), Some(0));
        for junk in ["", "u=rwx,g=rx,o=rx", "0888", "12345", "-1"] {
            assert_eq!(parse_umask(junk), None, "{junk:?}");
        }
    }
}

#[cfg(test)]
pub(crate) mod live_tests;
