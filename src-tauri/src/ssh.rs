use crate::agent_login::{self, LoginFailure};
use crate::credentials::SecretKind;
use crate::dial::{dial, note_login, was_rejected_recently, DialFailure, Entry, Route};
use crate::known_hosts::{fingerprint, KnownHosts, Verdict};
use crate::models::{AuthMethod, ServerCapabilities, ServerProfile};
use crate::server_files::ServerFiles;
use crate::ssh_agent::{self, Agent, AgentFailure, Wait};
use crate::storage::Store;
use serde::{Deserialize, Serialize};
use serde_json::json;
use ssh2::{Channel, ErrorCode, KeyboardInteractivePrompt, MethodType, Prompt, Session};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock, PoisonError, TryLockError,
};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use visit::VisitWatch;

pub(crate) mod visit;

const CONNECTION_PROBE_TIMEOUT: Duration = Duration::from_secs(8);
pub(crate) const COMMAND_TIMEOUT: Duration = Duration::from_secs(35);
/// Таймаут простоя для действительно долгих операций: пересборки Compose,
/// загрузки образов, обновления пакетов. Отмена действует и здесь.
pub(crate) const LONG_COMMAND_TIMEOUT: Duration = Duration::from_secs(300);
/// Предел вывода, когда вызывающий не задал свой: ни одна команда не может
/// наращивать буферы без ограничения.
pub(crate) const DEFAULT_OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
pub(crate) const MAX_LOG_OUTPUT_BYTES: usize = 1024 * 1024;
pub(crate) const KEEPALIVE_INTERVAL_SECONDS: u32 = 15;
const PENDING_CANCELLATION_TTL: Duration = Duration::from_secs(60);
/// Насколько должны разойтись часы, чтобы считать, что компьютер спал.
const SLEEP_NOTICED: Duration = Duration::from_secs(30);
const MAX_PENDING_CANCELLATIONS: usize = 1_024;
/// Чем выполняется скрипт, поданный через stdin. Переменную задаёт `env`:
/// оболочка входа бывает и `csh`, а она запись `ИМЯ=значение команда` не понимает.
const POSIX_SHELL: &str = "env LC_ALL=C sh -s";
/// Начало ошибки об изменившемся ключе сервера; дальше идёт JSON для окна.
const HOST_KEY_MISMATCH: &str = "HOST_KEY_MISMATCH:";
/// Начало ошибки о новом ключе сервера; дальше идёт JSON для окна.
const HOST_KEY_UNKNOWN: &str = "HOST_KEY_UNKNOWN:";
/// Начало ошибки о сбое подключения; дальше идёт JSON `ConnectionFailure`.
const CONNECTION_FAILED: &str = "CONNECTION_FAILED:";
/// Начало ошибки об отказе в действии с файлом; дальше идёт JSON
/// `FileFailure` из `file_failure.rs`.
pub(crate) const FILE_FAILED: &str = "FILE_FAILED:";
/// Начало ошибки с причиной отказа в действии со службой
/// (`services::ServiceFailure`).
pub(crate) const SERVICE_FAILED: &str = "SERVICE_FAILED:";
/// Начало ошибки с причиной отказа в действии с контейнером, образом, томом или
/// сетью (`container_failure::ContainerFailure`).
pub(crate) const CONTAINER_FAILED: &str = "CONTAINER_FAILED:";
/// Начало ошибки с причиной отказа в действии с проектом Compose
/// (`compose_failure::ComposeFailure`).
pub(crate) const COMPOSE_FAILED: &str = "COMPOSE_FAILED:";
/// Пометка отказа в чтении или изменении crontab (`cron_failure::CronFailure`).
pub(crate) const CRON_FAILED: &str = "CRON_FAILED:";
/// Пометка отказа в чтении или изменении файла SSH-ключей
/// (`key_failure::KeyFailure`).
pub(crate) const KEY_FAILED: &str = "KEY_FAILED:";
/// Пометка отказа в чтении или изменении файрвола
/// (`firewall_failure::FirewallFailure`).
pub(crate) const FIREWALL_FAILED: &str = "FIREWALL_FAILED:";
/// Пометка отказа в чтении или изменении учётных записей и групп
/// (`account_failure::AccountFailure`).
pub(crate) const ACCOUNT_FAILED: &str = "ACCOUNT_FAILED:";
/// Пометка отказа в чтении или изменении пакетов
/// (`package_failure::PackageFailure`).
pub(crate) const PACKAGE_FAILED: &str = "PACKAGE_FAILED:";
/// Пометка отказа туннеля (`tunnel_failure::TunnelFailure`).
pub(crate) const TUNNEL_FAILED: &str = "TUNNEL_FAILED:";
/// Пометка отказа сохранить или запустить команду пользователя
/// (`command_failure::CommandFailure`).
pub(crate) const COMMAND_FAILED: &str = "COMMAND_FAILED:";
/// Пометка отказа в действии с процессом (`process_failure::ProcessFailure`).
pub(crate) const PROCESS_FAILED: &str = "PROCESS_FAILED:";
/// Пометка отказа в перезагрузке или выключении (`power_failure::PowerFailure`).
pub(crate) const POWER_FAILED: &str = "POWER_FAILED:";
/// Пометка отказа в очистке (`cleanup_failure::CleanupFailure`).
pub(crate) const CLEANUP_FAILED: &str = "CLEANUP_FAILED:";
/// Пометка отказа в изменении автоматических обновлений (`security_failure.rs`).
pub(crate) const SECURITY_FAILED: &str = "SECURITY_FAILED:";
/// Начало ошибки о терминале; дальше идёт JSON `TerminalFailure`.
pub(crate) const TERMINAL_FAILED: &str = "TERMINAL_FAILED:";
/// Начало ошибки о журнале; дальше идёт JSON `LogFailure`.
pub(crate) const LOG_FAILED: &str = "LOG_FAILED:";
/// Начало ошибки о сохранении сервера; дальше идёт JSON `ServerFailure`.
pub(crate) const SERVER_FAILED: &str = "SERVER_FAILED:";
/// Начало ошибки о хранилище паролей; дальше идёт JSON `CredentialFailure`.
pub(crate) const CREDENTIAL_FAILED: &str = "CREDENTIAL_FAILED:";
/// Начало ошибки о файле со списком серверов; дальше идёт JSON `ServerListFailure`.
pub(crate) const SERVER_LIST_FAILED: &str = "SERVER_LIST_FAILED:";
pub const OPERATION_CANCELLED: &str = "Operation cancelled";

/// Шаг, на котором подключение прервалось. Назначается по месту в коде и по
/// коду ошибки системы или libssh2, но никогда по тексту: текст приходит от
/// сервера и доверия не заслуживает.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ConnectionStep {
    /// Адрес по имени не найден.
    Resolve,
    /// Сервер отказал в соединении: порт закрыт.
    Refused,
    /// Сервер не ответил за отведённое время.
    Timeout,
    /// До сервера нет пути по сети.
    Unreachable,
    /// Соединение есть, но обмен ключами SSH не состоялся или прервался вход.
    Handshake,
    /// Сервер закрыл соединение до приветствия вскоре после отклонённого входа:
    /// вероятно, на время он не принимает соединений с этого адреса.
    Penalized,
    /// Сервер отклонил вход.
    Authentication,
    /// Файл ключа не прочитан или не расшифрован; до сервера дело не дошло.
    PrivateKey,
    /// В настройках сервера нет ни пароля, ни файла ключа: входить нечем.
    NoSecret,
    /// ssh-agent не отвечает, или его адреса нет.
    AgentUnavailable,
    /// Выбранного ключа у агента нет; запертый агент отвечает так же.
    AgentKeyMissing,
    /// Агент не подписал вход: отказал сам или запрос отклонил пользователь.
    AgentRefused,
    /// Агент не ответил на просьбу о подписи до конца срока.
    AgentSilent,
}

impl ConnectionStep {
    /// Дело в агенте: спрашивать его снова без пользователя нельзя.
    pub(crate) fn is_agent(self) -> bool {
        matches!(
            self,
            Self::AgentUnavailable | Self::AgentKeyMissing | Self::AgentRefused | Self::AgentSilent
        )
    }

    /// Повтор без пользователя не поможет, а навредить может: сервер считает
    /// неудачные входы, а агент каждый раз просит подтверждение.
    pub(crate) fn needs_user(self) -> bool {
        self.is_agent()
            || matches!(
                self,
                Self::Authentication | Self::Penalized | Self::PrivateKey | Self::NoSecret
            )
    }

    /// Считает ли такой вход неудачным сам сервер. Вход, брошенный без подписи
    /// агента, sshd засчитывает так же, как неверный пароль.
    fn is_counted_by_server(self) -> bool {
        matches!(
            self,
            Self::Authentication | Self::AgentRefused | Self::AgentSilent
        )
    }
}

/// Причина, по которой не удалось подключиться. Интерфейс называет её на своём
/// языке по `step`, а `detail` показывает рядом как есть.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConnectionFailure {
    pub step: ConnectionStep,
    /// Сервер, на котором подключение прервалось: конечный или промежуточный.
    #[serde(default)]
    pub server_id: String,
    /// Имя сервера, на котором подключение прервалось: конечного или
    /// промежуточного.
    pub server: String,
    pub host: String,
    pub port: u16,
    /// Сообщение системы или сервера без изменений; пусто, если его нет.
    pub detail: String,
    /// Конечный сервер, если подключение прервалось на промежуточном.
    pub target: Option<String>,
    /// Причина одной английской строкой — для мест, где ошибка хранится
    /// текстом (состояние туннеля, отчёт файрвола), и для старых экранов.
    pub message: String,
    /// Чем входили, если сервер отклонил вход; на других шагах пусто.
    #[serde(default)]
    pub login: Option<Box<LoginAttempt>>,
    /// Сервер засчитал неудачный вход. Одного шага мало: агент может промолчать и
    /// до подключения, а способ, которого сервер не принимает, не пробуют.
    #[serde(default)]
    pub counted: bool,
}

/// Способ входа, который назвал сервер. Слова, которых приложение не знает,
/// сюда не попадают: текст сервера на экран не идёт.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum LoginKind {
    Password,
    /// Вопросы сервера; для входа по паролю годятся и они.
    KeyboardInteractive,
    PublicKey,
}

/// Отклонённая попытка входа. Пароля и фразы ключа здесь нет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LoginAttempt {
    /// Сервер, который отклонил вход: конечный или промежуточный.
    pub server_id: String,
    pub username: String,
    pub method: AuthMethod,
    /// Путь к файлу ключа или отпечаток и имя ключа у агента.
    pub key: Option<String>,
    /// Что сервер принимает; `None` — он не сказал.
    pub offers: Option<Vec<LoginKind>>,
    /// Сервер задал вопрос, на который приложение не отвечает: скорее всего,
    /// просит второй фактор, но так же выглядит и незнакомая просьба о пароле.
    pub second_factor: bool,
}

impl ConnectionFailure {
    /// Причина сбоя на сервере этого профиля.
    fn new(step: ConnectionStep, profile: &ServerProfile, detail: impl ToString) -> Self {
        let detail = detail.to_string();
        let subject = match step {
            ConnectionStep::Resolve => format!("Could not resolve {}", profile.host),
            ConnectionStep::Refused | ConnectionStep::Timeout | ConnectionStep::Unreachable => {
                format!("Could not reach {}", profile.host)
            }
            ConnectionStep::Handshake => format!("SSH handshake with {} failed", profile.host),
            ConnectionStep::Penalized => format!(
                "{} closes connections at once, probably because of the logins it rejected",
                profile.host
            ),
            ConnectionStep::Authentication => {
                format!("Authentication was rejected by {}", profile.name)
            }
            ConnectionStep::PrivateKey => {
                format!("The SSH private key for {} could not be used", profile.name)
            }
            ConnectionStep::NoSecret => {
                format!("No password or private key is stored for {}", profile.name)
            }
            ConnectionStep::AgentUnavailable => {
                format!("The SSH agent for {} is not available", profile.name)
            }
            ConnectionStep::AgentKeyMissing => {
                format!("The SSH agent has no key chosen for {}", profile.name)
            }
            ConnectionStep::AgentRefused => {
                format!("The SSH agent did not sign the login to {}", profile.name)
            }
            ConnectionStep::AgentSilent => {
                format!("The SSH agent did not answer in time for {}", profile.name)
            }
        };
        let message = if detail.is_empty() {
            subject
        } else {
            format!("{subject}: {detail}")
        };
        Self {
            step,
            server_id: profile.id.clone(),
            server: profile.name.clone(),
            host: profile.host.clone(),
            port: profile.port,
            detail,
            target: None,
            message,
            login: None,
            counted: false,
        }
    }

    /// Сервер отклонил вход, или начинать его незачем: способ не подходит.
    fn rejected(
        profile: &ServerProfile,
        offers: Option<&[LoginKind]>,
        second_factor: bool,
        detail: impl ToString,
    ) -> Self {
        let key = match profile.auth_method {
            AuthMethod::Password => None,
            AuthMethod::PrivateKey => profile.key_path.clone(),
            AuthMethod::Agent => profile.agent_key.as_deref().map(ssh_agent::describe),
        };
        Self {
            login: Some(Box::new(LoginAttempt {
                server_id: profile.id.clone(),
                username: profile.username.clone(),
                method: profile.auth_method.clone(),
                key,
                offers: offers.map(<[LoginKind]>::to_vec),
                second_factor,
            })),
            ..Self::new(ConnectionStep::Authentication, profile, detail)
        }
    }

    /// Причина по ошибке libssh2 во время входа.
    fn during_login(
        profile: &ServerProfile,
        offers: Option<&[LoginKind]>,
        error: &ssh2::Error,
    ) -> Self {
        match login_failure_step(error.code()) {
            ConnectionStep::Authentication => {
                Self::rejected(profile, offers, false, error.message())
            }
            step => Self::new(step, profile, error.message()),
        }
    }

    /// Ошибка со служебной пометкой: в таком виде причина идёт по бэкенду.
    /// Подробность лежит внутри JSON, поэтому её текст не может ни начать
    /// другую пометку, ни сменить шаг.
    fn into_error(self) -> String {
        // Структура из строк и чисел всегда превращается в JSON.
        let payload = serde_json::to_string(&self).unwrap_or_default();
        format!("{CONNECTION_FAILED}{payload}")
    }

    /// Читает причину из ошибки с пометкой; `None` для любой другой ошибки.
    pub(crate) fn parse(error: &str) -> Option<Self> {
        serde_json::from_str(error.strip_prefix(CONNECTION_FAILED)?).ok()
    }
}

/// Текст ошибки для мест, где она хранится или вставляется строкой: сбой
/// подключения назван своим сообщением, а не служебной пометкой с JSON.
pub(crate) fn error_text(error: &str) -> String {
    ConnectionFailure::parse(error).map_or_else(|| error.to_string(), |failure| failure.message)
}

/// Шаг сбоя по виду ошибки соединения; `None`, если вид ни о чём не говорит.
fn connect_step(kind: ErrorKind) -> Option<ConnectionStep> {
    match kind {
        ErrorKind::ConnectionRefused => Some(ConnectionStep::Refused),
        ErrorKind::TimedOut => Some(ConnectionStep::Timeout),
        ErrorKind::HostUnreachable
        | ErrorKind::NetworkUnreachable
        | ErrorKind::NetworkDown
        | ErrorKind::AddrNotAvailable => Some(ConnectionStep::Unreachable),
        _ => None,
    }
}

/// Шаг сбоя рукопожатия. Соединение, закрытое вскоре после отклонённого входа,
/// объясняется им: сам сервер причины не называет. Так ведут себя и
/// `PerSourcePenalties` в OpenSSH 9.8 и новее, и `fail2ban`.
fn handshake_failure_step(code: ErrorCode, rejected_recently: bool) -> ConnectionStep {
    // Коды из `libssh2.h`: нет приветствия, соединение закрыто при записи и чтении.
    const BANNER_RECV: i32 = -2;
    const SOCKET_SEND: i32 = -7;
    const SOCKET_DISCONNECT: i32 = -13;
    const SOCKET_RECV: i32 = -43;
    match code {
        ErrorCode::Session(BANNER_RECV | SOCKET_SEND | SOCKET_DISCONNECT | SOCKET_RECV)
            if rejected_recently =>
        {
            ConnectionStep::Penalized
        }
        _ => ConnectionStep::Handshake,
    }
}

/// Шаг сбоя входа по коду libssh2: файл ключа не прочитан или не расшифрован,
/// сервер замолчал, соединение оборвалось; всё остальное — отказ сервера.
///
/// Сообщение сервера о разрыве (`LIBSSH2_ERROR_SOCKET_DISCONNECT`) считается
/// отказом: так sshd отвечает, когда попытки входа исчерпаны, и повтор только
/// прибавил бы неудачных входов. Обрыв при входе по ключу libssh2 местами
/// сообщает тем же кодом, что и отказ, и отличить его нельзя.
fn login_failure_step(code: ErrorCode) -> ConnectionStep {
    // Коды из `libssh2.h`.
    const SOCKET_SEND: i32 = -7;
    const TIMEOUT: i32 = -9;
    const FILE: i32 = -16;
    const SOCKET_TIMEOUT: i32 = -30;
    const SOCKET_RECV: i32 = -43;
    match code {
        ErrorCode::Session(FILE) => ConnectionStep::PrivateKey,
        ErrorCode::Session(TIMEOUT | SOCKET_TIMEOUT) => ConnectionStep::Timeout,
        ErrorCode::Session(SOCKET_SEND | SOCKET_RECV) => ConnectionStep::Handshake,
        _ => ConnectionStep::Authentication,
    }
}

/// Способы входа из ответа сервера; `None`, если он ничего не назвал.
fn login_kinds(answer: &str) -> Option<Vec<LoginKind>> {
    (!answer.trim().is_empty()).then(|| {
        answer
            .split(',')
            .filter_map(|word| match word.trim() {
                "password" => Some(LoginKind::Password),
                "keyboard-interactive" => Some(LoginKind::KeyboardInteractive),
                "publickey" => Some(LoginKind::PublicKey),
                _ => None,
            })
            .collect()
    })
}

/// Годится ли способ входа из профиля. Если сервер способов не назвал, годится
/// любой: узнать это можно только попыткой.
fn is_accepted(method: &AuthMethod, offers: Option<&[LoginKind]>) -> bool {
    offers.is_none_or(|offers| {
        offers.iter().any(|kind| match method {
            AuthMethod::Password => *kind != LoginKind::PublicKey,
            AuthMethod::PrivateKey | AuthMethod::Agent => *kind == LoginKind::PublicKey,
        })
    })
}

/// Спрашивает, чем на сервер можно войти. Вопрос обязан быть первым запросом
/// входа в соединении: тогда OpenSSH не засчитывает его неудачей. Сервер, у
/// которого входить незачем, после вопроса уже впустил.
fn ask_login_kinds(
    session: &Session,
    profile: &ServerProfile,
) -> Result<Option<Vec<LoginKind>>, String> {
    match session.auth_methods(&profile.username) {
        Ok(answer) => Ok(login_kinds(answer)),
        // Входить по пропавшей связи — ждать ещё один срок.
        Err(error)
            if matches!(
                login_failure_step(error.code()),
                ConnectionStep::Timeout | ConnectionStep::Handshake
            ) =>
        {
            Err(ConnectionFailure::during_login(profile, None, &error).into_error())
        }
        Err(_) => Ok(None),
    }
}

/// Для чего открыто соединение сервера. У каждого назначения своё соединение,
/// поэтому долгая работа не задерживает экраны: команда держит соединение всё
/// время, пока выполняется.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ConnectionUse {
    /// Чтения и короткие действия экранов.
    Screens,
    /// Передача файлов, пакеты, Compose, загрузка образа, файрвол.
    LongWork,
    /// Сохранённые команды: `tail -f` работает, пока его не остановят, и держал
    /// бы на общем соединении, например, запрет в файрволе.
    Commands,
}

/// Соединение из кэша и профиль, с которым оно открыто.
struct Cached<C> {
    profile_key: String,
    client: Arc<Mutex<C>>,
}

/// Открытые соединения по паре «сервер, назначение». Тип соединения —
/// параметр, чтобы правила кэша проверялись тестами без сети.
struct ConnectionCache<C> {
    entries: HashMap<(String, ConnectionUse), Cached<C>>,
}

impl<C> ConnectionCache<C> {
    /// Пустой кэш.
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// Соединение сервера для этого назначения, если оно открыто с тем же
    /// профилем. Соединение с прежним профилем из кэша убирается: адрес или
    /// вход изменились. Убирается и то, работа с которым оборвалась паникой: в
    /// каком оно состоянии, неизвестно.
    fn reusable(
        &mut self,
        server_id: &str,
        purpose: ConnectionUse,
        profile_key: &str,
    ) -> Option<Arc<Mutex<C>>> {
        let slot = (server_id.to_string(), purpose);
        if self
            .entries
            .get(&slot)
            .is_some_and(|cached| cached.profile_key != profile_key || cached.client.is_poisoned())
        {
            self.entries.remove(&slot);
        }
        self.entries.get(&slot).map(|cached| cached.client.clone())
    }

    /// Запоминает новое соединение вместо прежнего.
    fn remember(
        &mut self,
        server_id: &str,
        purpose: ConnectionUse,
        profile_key: String,
        client: Arc<Mutex<C>>,
    ) {
        self.entries.insert(
            (server_id.to_string(), purpose),
            Cached {
                profile_key,
                client,
            },
        );
    }

    /// Убирает соединение, если в кэше всё ещё оно: пока команда работала, его
    /// могли заменить новым.
    fn forget(
        &mut self,
        server_id: &str,
        purpose: ConnectionUse,
        profile_key: &str,
        client: &Arc<Mutex<C>>,
    ) {
        let slot = (server_id.to_string(), purpose);
        if self.entries.get(&slot).is_some_and(|cached| {
            cached.profile_key == profile_key && Arc::ptr_eq(&cached.client, client)
        }) {
            self.entries.remove(&slot);
        }
    }

    /// Забирает из кэша все соединения сервера.
    fn take_server(&mut self, server_id: &str) -> Vec<Arc<Mutex<C>>> {
        [
            ConnectionUse::Screens,
            ConnectionUse::LongWork,
            ConnectionUse::Commands,
        ]
        .into_iter()
        .filter_map(|purpose| self.entries.remove(&(server_id.to_string(), purpose)))
        .map(|cached| cached.client)
        .collect()
    }
}

struct OperationState {
    cancelled: Arc<AtomicBool>,
    pending_since: Option<Instant>,
    /// Когда операция началась, по настенным часам и по часам, которые во сне
    /// компьютера стоят; `None`, пока пришла только её отмена.
    started: Option<(SystemTime, Instant)>,
}

pub(crate) struct OperationHandle {
    id: String,
    cancelled: Arc<AtomicBool>,
}

impl OperationHandle {
    pub(crate) fn cancellation(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }
}

static CONNECTIONS: OnceLock<Mutex<ConnectionCache<SshClient>>> = OnceLock::new();
static OPERATIONS: OnceLock<Mutex<HashMap<String, OperationState>>> = OnceLock::new();

fn connections() -> &'static Mutex<ConnectionCache<SshClient>> {
    CONNECTIONS.get_or_init(|| Mutex::new(ConnectionCache::new()))
}

fn operations() -> &'static Mutex<HashMap<String, OperationState>> {
    OPERATIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub struct ExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

/// Вывод команды в том виде, в каком его прислал сервер. `truncated`
/// выставлен, если любой из потоков упёрся в предел и байты отброшены.
pub(crate) struct RawOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub exit_code: i32,
    pub truncated: bool,
}

/// Среда контейнеров на сервере и права, с которыми она доступна.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContainerRuntime {
    /// `docker` или `podman`.
    pub program: String,
    /// Пользователю соединения доступ закрыт, команды идут от root.
    pub as_root: bool,
}

pub struct SshClient {
    session: Session,
    /// Адрес, с которым соединён этот компьютер: сервера или первого из
    /// промежуточных.
    address: SocketAddr,
    cancellation: Option<Arc<AtomicBool>>,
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
    pub(crate) fn connect_with_cancellation(
        profile: &ServerProfile,
        cancellation: Option<&Arc<AtomicBool>>,
        store: &Store,
    ) -> Result<Self, String> {
        let mut visited = Vec::new();
        Self::connect_profile(
            profile,
            cancellation,
            store,
            &mut visited,
            Entry::Fresh,
            None,
        )
    }

    /// Подключается ещё раз туда же, куда ведёт это соединение: проверка, что
    /// сервер по-прежнему пускает. При подключении через промежуточный сервер
    /// это относится к участку до него.
    pub(crate) fn connect_again(
        &self,
        profile: &ServerProfile,
        store: &Store,
    ) -> Result<Self, String> {
        let mut visited = Vec::new();
        Self::connect_profile(
            profile,
            None,
            store,
            &mut visited,
            Entry::Again(self.address),
            None,
        )
    }

    /// Подключается и входит; промежуточные серверы подключаются так же.
    /// `visited` — уже пройденные профили: по ним замечается круг. `watch` — сторож
    /// визита, если это визит.
    fn connect_profile(
        profile: &ServerProfile,
        cancellation: Option<&Arc<AtomicBool>>,
        store: &Store,
        visited: &mut Vec<String>,
        entry: Entry,
        watch: Option<&VisitWatch>,
    ) -> Result<Self, String> {
        if visited.iter().any(|id| id == &profile.id) {
            return Err("Bastion profiles contain a connection cycle".to_string());
        }
        if visited.len() >= 16 {
            return Err("Bastion chains are limited to 16 profiles".to_string());
        }
        visited.push(profile.id.clone());
        // Без ключа у агента незачем беспокоить сервер: брошенный вход он
        // посчитал бы неудачным.
        let agent = match profile.auth_method {
            AuthMethod::Agent => Some(ready_agent(profile, cancellation)?),
            AuthMethod::Password | AuthMethod::PrivateKey => None,
        };
        let (session, address) = open_session(profile, cancellation, store, visited, entry, watch)?;
        verify_host_key(&session, profile, store)?;
        let mut tried = false;
        let login = ask_login_kinds(&session, profile).and_then(|offers| {
            let offers = offers.as_deref();
            if session.authenticated() {
                return Ok(());
            }
            // Сервер засчитал бы неудачу, а удаться такой вход не может.
            if !is_accepted(&profile.auth_method, offers) {
                return Err(ConnectionFailure::rejected(profile, offers, false, "").into_error());
            }
            let Some((agent, key)) = &agent else {
                tried = true;
                return authenticate(&session, profile, store, offers);
            };
            // Подтвердить подпись пользователь не успел бы, а брошенный вход сервер
            // посчитал бы неудачей.
            if watch.is_some_and(|watch| watch.sign_wait() < visit::SHORTEST_SIGN_WAIT) {
                return Err(visit::too_slow(profile).into_error());
            }
            tried = true;
            let limit = match (watch, entry) {
                (Some(watch), _) => watch.sign_wait(),
                (None, Entry::Fresh) => ssh_agent::SIGN_WAIT,
                (None, Entry::Again(_)) => ssh_agent::CHECK_WAIT,
            };
            let wait = Wait {
                limit,
                cancellation,
            };
            login_with_agent(&session, profile, offers, agent, key, wait)
        });
        // Соединение, которое закрыл сторож визита, libssh2 путает с отказом.
        let cut = watch.is_some_and(|watch| watch.ended().is_some());
        let rejected = login.as_ref().is_err_and(|error| {
            // Отмена во время входа бывает только при ожидании агента.
            error == OPERATION_CANCELLED
                || !cut
                    && ConnectionFailure::parse(error)
                        .is_some_and(|failure| failure.step.is_counted_by_server())
        });
        // Вход, который не начинали, сервер неудачей не считал и адрес за него не закроет.
        if (tried && rejected) || login.is_ok() {
            note_login(route_of(profile), rejected);
        }
        login.map_err(|error| match ConnectionFailure::parse(&error) {
            Some(mut failure) if tried && rejected => {
                failure.counted = true;
                failure.into_error()
            }
            _ => error,
        })?;
        session.set_keepalive(true, KEEPALIVE_INTERVAL_SECONDS);
        ensure_not_cancelled(cancellation)?;
        visited.pop();
        Ok(Self {
            session,
            address,
            cancellation: None,
            capabilities: None,
            container_runtime: None,
            umask: None,
            committed: false,
        })
    }

    /// Подключается напрямую к одноразовому тестовому серверу, без хранилища
    /// профилей и `known_hosts`. Только для тестов, которые идут против
    /// `scripts/alpine-ssh-test-servers.sh`.
    #[cfg(test)]
    pub(crate) fn connect_for_tests(
        address: &str,
        user: &str,
        password: &str,
    ) -> Result<Self, String> {
        // Сроки нужны тестам, которые проверяют закрытый файрволом порт:
        // без них попытка соединения висела бы до срока операционной системы.
        let address: std::net::SocketAddr = address.parse().map_err(|_| "bad address")?;
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
            .map_err(|error| error.to_string())?;
        let mut session = Session::new().map_err(|error| error.to_string())?;
        session.set_tcp_stream(stream);
        session.set_timeout(8_000);
        session.handshake().map_err(|error| error.to_string())?;
        session
            .userauth_password(user, password)
            .map_err(|error| error.to_string())?;
        session.set_timeout(0);
        Ok(Self {
            session,
            address,
            cancellation: None,
            capabilities: None,
            container_runtime: None,
            umask: None,
            committed: false,
        })
    }

    fn set_cancellation(&mut self, cancellation: Option<Arc<AtomicBool>>) {
        self.cancellation = cancellation;
    }

    /// Отвязывает соединение от отмены операции. Нужно и операции, которая
    /// начала менять сервер: отмена не должна прервать чтение, по которому
    /// узнаётся, что изменилось.
    pub(crate) fn clear_cancellation(&mut self) {
        self.cancellation = None;
    }

    pub fn check_cancelled(&self) -> Result<(), String> {
        ensure_not_cancelled(self.cancellation.as_ref())
    }

    pub(crate) fn cancellation_token(&self) -> Option<Arc<AtomicBool>> {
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

    fn connection_is_usable(&mut self) -> bool {
        if !self.session.authenticated() {
            return false;
        }
        match self.session.keepalive_send() {
            Ok(_) => true,
            Err(error) if error.code() == ErrorCode::Session(-37) => true,
            Err(_) => false,
        }
    }

    pub fn exec(&mut self, command: &str) -> Result<ExecOutput, String> {
        self.exec_with_input(command, None)
    }

    pub fn exec_with_input(
        &mut self,
        command: &str,
        input: Option<&[u8]>,
    ) -> Result<ExecOutput, String> {
        self.exec_with_input_limited(command, input, None)
    }

    pub(crate) fn exec_posix_script_bounded(
        &mut self,
        script: &str,
        arguments: &[&str],
        max_output_bytes: usize,
    ) -> Result<String, String> {
        self.exec_posix_script_bounded_with_timeout(
            script,
            arguments,
            max_output_bytes,
            COMMAND_TIMEOUT,
        )
    }

    /// Выполняет скрипт, который собирает сведения и пропускает то, чего
    /// сервер не дал. Возвращает вывод с любым кодом выхода: чего в выводе
    /// нет, решает вызывающий. Ошибка — обрыв, отмена и вывод сверх предела.
    pub(crate) fn exec_posix_survey(
        &mut self,
        script: &str,
        max_output_bytes: usize,
    ) -> Result<ExecOutput, String> {
        let output = self.exec_with_input_limited_timeout(
            &posix_script_command(POSIX_SHELL, &[]),
            Some(script.as_bytes()),
            Some(max_output_bytes.saturating_add(1)),
            COMMAND_TIMEOUT,
        )?;
        ensure_output_fits(&output, max_output_bytes)?;
        Ok(output)
    }

    pub(crate) fn exec_posix_script_bounded_with_timeout(
        &mut self,
        script: &str,
        arguments: &[&str],
        max_output_bytes: usize,
        idle_timeout: Duration,
    ) -> Result<String, String> {
        let command = posix_script_command(POSIX_SHELL, arguments);
        execute_posix_script_bounded(
            self,
            &command,
            script.as_bytes(),
            max_output_bytes,
            idle_timeout,
        )
    }

    pub(crate) fn exec_bounded_with_timeout(
        &mut self,
        command: &str,
        max_output_bytes: usize,
        idle_timeout: Duration,
    ) -> Result<ExecOutput, String> {
        self.exec_with_input_limited_timeout(
            command,
            None,
            Some(max_output_bytes.saturating_add(1)),
            idle_timeout,
        )
    }

    fn exec_with_input_limited(
        &mut self,
        command: &str,
        input: Option<&[u8]>,
        output_limit: Option<usize>,
    ) -> Result<ExecOutput, String> {
        self.exec_with_input_limited_timeout(command, input, output_limit, COMMAND_TIMEOUT)
    }

    fn exec_with_input_limited_timeout(
        &mut self,
        command: &str,
        input: Option<&[u8]>,
        output_limit: Option<usize>,
        idle_timeout: Duration,
    ) -> Result<ExecOutput, String> {
        let raw = self.exec_raw(command, input, output_limit, idle_timeout, true)?;
        Ok(ExecOutput {
            stdout: String::from_utf8_lossy(&raw.stdout).to_string(),
            stderr: String::from_utf8_lossy(&raw.stderr).to_string(),
            exit_code: raw.exit_code,
        })
    }

    /// Выполняет команду и возвращает её вывод байт в байт. При выключенном
    /// `cancellable` отмена операции команду не прерывает: так запускают шаг,
    /// который нельзя останавливать на середине.
    pub(crate) fn exec_raw(
        &mut self,
        command: &str,
        input: Option<&[u8]>,
        output_limit: Option<usize>,
        idle_timeout: Duration,
        cancellable: bool,
    ) -> Result<RawOutput, String> {
        if cancellable {
            self.check_cancelled()?;
        }
        // Предел вывода обязателен: без явного значения действует предел по
        // умолчанию, чтобы неисправный сервер не мог бесконечно наращивать
        // эти буферы.
        let output_limit = Some(output_limit.unwrap_or(DEFAULT_OUTPUT_LIMIT));
        let mut channel = self
            .session
            .channel_session()
            .map_err(|error| format!("Could not open SSH command channel: {error}"))?;
        channel
            .exec(command)
            .map_err(|error| format!("Could not execute remote command: {error}"))?;
        if let Some(input) = input {
            if cancellable {
                self.check_cancelled()?;
            }
            channel
                .write_all(input)
                .map_err(|error| format!("Could not send command input: {error}"))?;
            channel
                .send_eof()
                .map_err(|error| format!("Could not finish command input: {error}"))?;
        }
        if cancellable {
            self.check_cancelled()?;
        }
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut truncated = false;
        let mut stderr_channel = channel.stderr();
        let mut stdout_buffer = [0u8; 32 * 1024];
        let mut stderr_buffer = [0u8; 32 * 1024];
        self.set_nonblocking()?;
        let mut last_progress = Instant::now();
        let read_result = (|| -> Result<(), String> {
            loop {
                if cancellable {
                    self.check_cancelled()?;
                }
                if last_progress.elapsed() > idle_timeout {
                    return Err(format!(
                        "Remote command timed out after {} seconds without output",
                        idle_timeout.as_secs()
                    ));
                }
                let mut made_progress = false;
                match channel.read(&mut stdout_buffer) {
                    Ok(size) if size > 0 => {
                        truncated |=
                            append_output(&mut stdout, &stdout_buffer[..size], output_limit);
                        made_progress = true;
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                    Err(error) => return Err(format!("Could not read remote output: {error}")),
                }
                match stderr_channel.read(&mut stderr_buffer) {
                    Ok(size) if size > 0 => {
                        truncated |=
                            append_output(&mut stderr, &stderr_buffer[..size], output_limit);
                        made_progress = true;
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                    Err(error) => {
                        return Err(format!("Could not read remote error output: {error}"))
                    }
                }
                if channel.eof() {
                    break;
                }
                if made_progress {
                    last_progress = Instant::now();
                }
                if !made_progress {
                    thread::sleep(Duration::from_millis(25));
                }
            }
            Ok(())
        })();
        if let Err(error) = read_result {
            // Канал закрывается, пока сессия не ждёт: ждущая простояла бы, пока
            // на сервере жив процесс, а он после отмены может работать ещё
            // долго (установка пакетов идёт до конца).
            drop(stderr_channel);
            drop(channel);
            self.set_blocking()?;
            return Err(error);
        }
        self.set_blocking()?;
        if cancellable {
            self.check_cancelled()?;
        }
        channel
            .wait_close()
            .map_err(|error| format!("Could not close remote command: {error}"))?;
        // Для процесса, убитого сигналом, libssh2 отдаёт код 0: без этой
        // проверки прерванная команда выглядела бы успешной.
        if let Some(signal) = channel
            .exit_signal()
            .ok()
            .and_then(|status| status.exit_signal)
        {
            return Err(format!(
                "The remote command was stopped by signal {}",
                sanitize_remote_message(&signal)
            ));
        }
        let exit_code = channel.exit_status().unwrap_or(-1);
        Ok(RawOutput {
            stdout,
            stderr,
            exit_code,
            truncated,
        })
    }

    /// Выполняет команду, отдавая её stdout и stderr по мере прихода. После
    /// каждого чтения, в том числе пустого, `watch` решает, что делать дальше.
    /// Срока ожидания и отмены здесь нет: за ними следит вызывающий.
    ///
    /// Канал открывает вызывающий: пока его нет, команда точно не отправлена.
    /// Ввод остаётся открытым до конца. `Ok` — `watch` закончил сам или сервер
    /// закрыл вывод; ошибка — связь оборвалась, и что стало с командой,
    /// неизвестно.
    pub(crate) fn exec_live(
        &mut self,
        mut channel: Channel,
        command: &str,
        input: &[u8],
        mut watch: impl FnMut(&[u8], &[u8]) -> LiveStep,
    ) -> Result<(), String> {
        channel
            .exec(command)
            .map_err(|error| format!("Could not execute remote command: {error}"))?;
        channel
            .write_all(input)
            .map_err(|error| format!("Could not send command input: {error}"))?;
        let mut aside = channel.stderr();
        let (mut output, mut complaint) = ([0u8; 32 * 1024], [0u8; 32 * 1024]);
        let mut unsent: Vec<u8> = Vec::new();
        self.set_nonblocking()?;
        let result = loop {
            // Конец вывода проверяется до чтения: после него новых данных нет.
            let finished = channel.eof();
            let sizes = read_available(&mut channel, &mut output)
                .and_then(|size| Ok((size, read_available(&mut aside, &mut complaint)?)));
            let (printed, said) = match sizes {
                Ok(sizes) => sizes,
                Err(error) => break Err(format!("Could not read remote output: {error}")),
            };
            match watch(&output[..printed], &complaint[..said]) {
                LiveStep::Finish => break Ok(()),
                LiveStep::Send(bytes) => unsent.extend_from_slice(bytes),
                LiveStep::Wait => {}
            }
            if !unsent.is_empty() {
                match channel.write(&unsent) {
                    Ok(size) => {
                        unsent.drain(..size);
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                    // Команда могла закончиться раньше, чем дошло слово.
                    Err(_) => unsent.clear(),
                }
            }
            if printed == 0 && said == 0 {
                if finished {
                    break Ok(());
                }
                thread::sleep(Duration::from_millis(25));
            }
        };
        // Канал закрывается, пока сессия не ждёт: на сервере его могут держать
        // процессы, оставшиеся в фоне.
        drop(aside);
        drop(channel);
        self.set_blocking()?;
        result
    }

    /// Маска прав (umask) подключённого пользователя. Команда `umask` есть и
    /// в `sh`, и в `csh`; обе печатают восьмеричное число.
    pub(crate) fn umask(&mut self) -> Result<u32, String> {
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

    pub fn exec_ok(&mut self, command: &str) -> Result<String, String> {
        let output = self.exec(command)?;
        if output.exit_code != 0 {
            return Err(command_error(&output));
        }
        Ok(output.stdout)
    }

    pub fn open_channel(&mut self) -> Result<Channel, String> {
        self.session
            .channel_session()
            .map_err(|error| format!("Could not open SSH terminal channel: {error}"))
    }

    pub fn direct_tcpip(&mut self, host: &str, port: u16) -> Result<Channel, String> {
        self.session
            .channel_direct_tcpip(host, port, None)
            .map_err(|error| format!("Could not open forwarded SSH channel: {error}"))
    }

    pub fn sftp(&self) -> Result<ServerFiles, String> {
        self.session
            .sftp()
            .map(ServerFiles::new)
            .map_err(|error| format!("Could not open SFTP subsystem: {error}"))
    }

    pub fn request_pty(channel: &mut Channel, cols: u32, rows: u32) -> Result<(), String> {
        channel
            .request_pty("xterm-256color", None, Some((cols, rows, 0, 0)))
            .map_err(|error| format!("Could not allocate a remote terminal: {error}"))
    }

    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    pub fn set_nonblocking(&mut self) -> Result<(), String> {
        // Сам поток TCP остаётся блокирующим. Переключение режима у копии
        // потока может оставить транспорт libssh2 неблокирующим после команды,
        // и тогда подсистема SFTP позже не запускается надёжно.
        self.session.set_blocking(false);
        Ok(())
    }

    fn set_blocking(&mut self) -> Result<(), String> {
        self.session.set_blocking(true);
        Ok(())
    }

    pub fn disconnect(&self) -> Result<(), String> {
        self.session
            .disconnect(None, "Disconnected by servmgrbox", None)
            .map_err(|error| format!("Could not disconnect SSH session: {error}"))
    }
}

/// Что делать дальше команде, вывод которой читается по ходу (`exec_live`).
pub(crate) enum LiveStep {
    /// Читать дальше.
    Wait,
    /// Дописать это во ввод команды и читать дальше.
    Send(&'static [u8]),
    /// Закончить, не дожидаясь конца вывода.
    Finish,
}

/// Читает то, что уже пришло; ноль, если ничего.
fn read_available(stream: &mut impl Read, buffer: &mut [u8]) -> std::io::Result<usize> {
    match stream.read(buffer) {
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
            Ok(0)
        }
        answer => answer,
    }
}

/// Дописывает часть вывода до предела и сообщает, были ли отброшены байты.
fn append_output(buffer: &mut Vec<u8>, chunk: &[u8], limit: Option<usize>) -> bool {
    let Some(limit) = limit else {
        buffer.extend_from_slice(chunk);
        return false;
    };
    let remaining = limit.saturating_sub(buffer.len());
    let kept = chunk.len().min(remaining);
    buffer.extend_from_slice(&chunk[..kept]);
    kept < chunk.len()
}

/// Каким путём приходят на сервер этого профиля.
fn route_of(profile: &ServerProfile) -> Route {
    Route {
        jump: profile.jump_host_id.clone(),
        host: profile.host.clone(),
        port: profile.port,
    }
}

/// Открывает соединение и согласует ключи; входа ещё нет. Вместе с сеансом
/// отдаёт адрес, с которым соединён этот компьютер.
fn open_session(
    profile: &ServerProfile,
    cancellation: Option<&Arc<AtomicBool>>,
    store: &Store,
    visited: &mut Vec<String>,
    entry: Entry,
    watch: Option<&VisitWatch>,
) -> Result<(Session, SocketAddr), String> {
    ensure_not_cancelled(cancellation)?;
    let (tcp, address) = if let Some(jump_host_id) = profile.jump_host_id.as_deref() {
        let jump_profile = store
            .get_server(jump_host_id)
            .map_err(|_| format!("The bastion selected for {} no longer exists", profile.name))?;
        // Промежуточные узлы всегда сверяются с known_hosts; проверку
        // пропускает только первое знакомство и только для своей цели.
        let jump_client =
            SshClient::connect_profile(&jump_profile, cancellation, store, visited, entry, watch)
                .map_err(|error| through_bastion(&jump_profile.name, &profile.name, error))?;
        let address = jump_client.address;
        (
            jump_stream(jump_client, profile, cancellation.cloned())?,
            address,
        )
    } else {
        let direct = direct_stream(profile, cancellation, entry)?;
        if let Some(watch) = watch {
            watch.hold(&direct.0)?;
        }
        direct
    };
    ensure_not_cancelled(cancellation)?;
    tcp.set_read_timeout(Some(COMMAND_TIMEOUT)).ok();
    tcp.set_write_timeout(Some(COMMAND_TIMEOUT)).ok();
    let mut session =
        Session::new().map_err(|error| format!("Could not create SSH session: {error}"))?;
    session.set_tcp_stream(tcp);
    session.set_timeout(COMMAND_TIMEOUT.as_millis().min(u32::MAX as u128) as u32);
    prefer_known_key_types(&session, profile, store)?;
    session.handshake().map_err(|error| {
        let step = handshake_failure_step(error.code(), was_rejected_recently(route_of(profile)));
        ConnectionFailure::new(step, profile, error.message()).into_error()
    })?;
    ensure_not_cancelled(cancellation)?;
    Ok((session, address))
}

/// Служебная ли это ошибка: отмена или ошибка с пометкой, по которой
/// интерфейс задаёт вопрос или называет причину. Такую ошибку передают дальше
/// как есть; любая другая — текст для человека.
pub(crate) fn is_control_error(error: &str) -> bool {
    error == OPERATION_CANCELLED
        || CONTROL_MARKERS
            .iter()
            .any(|marker| error.starts_with(marker))
}

/// Называет промежуточный сервер в его ошибке. Отмена и служебные ошибки
/// остаются как есть: по их началу интерфейс задаёт вопрос о ключе сервера или
/// мастер-пароле. Причина сбоя подключения остаётся причиной промежуточного
/// сервера и получает имя сервера, к которому из-за неё не подключились; в
/// цепочке это имя перезаписывается до конечного.
fn through_bastion(name: &str, target: &str, error: String) -> String {
    if let Some(mut failure) = ConnectionFailure::parse(&error) {
        failure.target = Some(target.to_string());
        failure.message = format!("Could not connect through {name}: {}", failure.message);
        return failure.into_error();
    }
    if is_control_error(&error) {
        error
    } else {
        format!("Could not connect through {name}: {error}")
    }
}

/// Открывает соединение с самим сервером, без промежуточного.
fn direct_stream(
    profile: &ServerProfile,
    cancellation: Option<&Arc<AtomicBool>>,
    entry: Entry,
) -> Result<(TcpStream, SocketAddr), String> {
    let may_continue = || ensure_not_cancelled(cancellation);
    dial(&profile.host, profile.port, entry, may_continue).map_err(|failure| match failure {
        DialFailure::Stopped(error) => error,
        DialFailure::Unresolved(detail) => {
            ConnectionFailure::new(ConnectionStep::Resolve, profile, detail).into_error()
        }
        DialFailure::Unreachable(kind, detail) => match connect_step(kind) {
            Some(step) => ConnectionFailure::new(step, profile, detail).into_error(),
            None => format!("Could not reach {}: {detail}", profile.host),
        },
    })
}

fn jump_stream(
    mut jump_client: SshClient,
    target: &ServerProfile,
    cancellation: Option<Arc<AtomicBool>>,
) -> Result<TcpStream, String> {
    ensure_not_cancelled(cancellation.as_ref())?;
    let channel = jump_client.direct_tcpip(&target.host, target.port)?;
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("Could not prepare the bastion relay: {error}"))?;
    let relay_address = listener
        .local_addr()
        .map_err(|error| format!("Could not prepare the bastion relay: {error}"))?;
    let transport = TcpStream::connect(relay_address)
        .map_err(|error| format!("Could not prepare the bastion relay: {error}"))?;
    let (relay, _) = listener
        .accept()
        .map_err(|error| format!("Could not prepare the bastion relay: {error}"))?;
    thread::spawn(move || {
        match relay_jump(&mut jump_client, channel, relay, cancellation.as_ref()) {
            // Визит окончен или операция отменена: так ретранслятор и заканчивают.
            Err(error) if error == OPERATION_CANCELLED => {}
            Err(error) => eprintln!("servmgrbox bastion relay closed: {error}"),
            Ok(()) => {}
        }
    });
    Ok(transport)
}

fn relay_jump(
    client: &mut SshClient,
    mut channel: Channel,
    mut socket: TcpStream,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<(), String> {
    socket
        .set_nonblocking(true)
        .map_err(|error| format!("Could not configure the bastion relay: {error}"))?;
    client.set_nonblocking()?;
    let mut socket_buffer = [0u8; 32 * 1024];
    let mut channel_buffer = [0u8; 32 * 1024];
    let mut to_channel = Vec::new();
    let mut to_socket = Vec::new();
    let mut socket_eof = false;
    let mut sent_eof = false;
    let mut next_keepalive =
        Instant::now() + Duration::from_secs(KEEPALIVE_INTERVAL_SECONDS.into());
    loop {
        ensure_not_cancelled(cancellation)?;
        let mut progressed = false;
        if Instant::now() >= next_keepalive {
            let _ = client.session_mut().keepalive_send();
            next_keepalive =
                Instant::now() + Duration::from_secs(KEEPALIVE_INTERVAL_SECONDS.into());
        }
        if !socket_eof && to_channel.len() < 256 * 1024 {
            match socket.read(&mut socket_buffer) {
                Ok(0) => socket_eof = true,
                Ok(size) => {
                    to_channel.extend_from_slice(&socket_buffer[..size]);
                    progressed = true;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(format!("Bastion relay read failed: {error}")),
            }
        }
        if !to_channel.is_empty() {
            match channel.write(&to_channel) {
                Ok(size) => {
                    to_channel.drain(..size);
                    progressed = true;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(format!("Bastion channel write failed: {error}")),
            }
        } else if socket_eof && !sent_eof {
            let _ = channel.send_eof();
            sent_eof = true;
        }
        if to_socket.len() < 256 * 1024 {
            match channel.read(&mut channel_buffer) {
                Ok(size) if size > 0 => {
                    to_socket.extend_from_slice(&channel_buffer[..size]);
                    progressed = true;
                }
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(format!("Bastion channel read failed: {error}")),
            }
        }
        if !to_socket.is_empty() {
            match socket.write(&to_socket) {
                Ok(size) => {
                    to_socket.drain(..size);
                    progressed = true;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(format!("Bastion relay write failed: {error}")),
            }
        }
        if channel.eof() && to_socket.is_empty() {
            return Ok(());
        }
        if !progressed {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

struct PasswordPrompter<'a> {
    password: &'a str,
    password_sent: bool,
    mfa_prompt: Option<String>,
}

impl<'a> PasswordPrompter<'a> {
    fn new(password: &'a str) -> Self {
        Self {
            password,
            password_sent: false,
            mfa_prompt: None,
        }
    }

    fn looks_like_password_prompt(prompt: &Prompt<'_>) -> bool {
        if prompt.echo {
            return false;
        }
        let lower = prompt.text.to_lowercase();
        if lower.contains("verification")
            || lower.contains("passcode")
            || lower.contains("otp")
            || lower.contains("one-time")
            || lower.contains("token")
            || lower.contains("authenticator")
            || lower.contains("duo")
            || lower.contains("yubikey")
        {
            return false;
        }
        lower.contains("password") || lower.trim().is_empty() || lower.trim() == ":"
    }
}

impl<'a> KeyboardInteractivePrompt for PasswordPrompter<'a> {
    fn prompt<'b>(
        &mut self,
        _username: &str,
        _instructions: &str,
        prompts: &[Prompt<'b>],
    ) -> Vec<String> {
        let mut responses = Vec::with_capacity(prompts.len());

        for prompt in prompts {
            if !self.password_sent && Self::looks_like_password_prompt(prompt) {
                self.password_sent = true;
                responses.push(self.password.to_string());
            } else {
                if self.mfa_prompt.is_none() {
                    let text = prompt.text.trim();
                    let desc = if text.is_empty() {
                        "secondary challenge"
                    } else {
                        text
                    };
                    self.mfa_prompt = Some(desc.to_string());
                }
                responses.push(String::new());
            }
        }

        responses
    }
}

/// Ошибка подключения из отказа агента; отмена остаётся отменой.
fn agent_failure(profile: &ServerProfile, failure: AgentFailure) -> String {
    let (step, detail) = match failure {
        AgentFailure::Cancelled => return OPERATION_CANCELLED.to_string(),
        AgentFailure::NoAddress => (
            ConnectionStep::AgentUnavailable,
            "SSH_AUTH_SOCK is not set".to_string(),
        ),
        AgentFailure::Unavailable(detail) => (ConnectionStep::AgentUnavailable, detail),
        AgentFailure::KeyMissing => (
            ConnectionStep::AgentKeyMissing,
            ssh_agent::describe(profile.agent_key.as_deref().unwrap_or_default()),
        ),
        AgentFailure::Refused(detail) => (ConnectionStep::AgentRefused, detail),
        AgentFailure::Silent(_) => (ConnectionStep::AgentSilent, String::new()),
    };
    ConnectionFailure::new(step, profile, detail).into_error()
}

/// Агент этого сервера и данные выбранного ключа, если ключ у агента есть.
/// Подписи не просит.
fn ready_agent(
    profile: &ServerProfile,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<(Agent, Vec<u8>), String> {
    let key = profile
        .agent_key
        .as_deref()
        .and_then(ssh_agent::blob_of)
        .ok_or_else(|| {
            ConnectionFailure::new(ConnectionStep::NoSecret, profile, "").into_error()
        })?;
    let wait = Wait {
        limit: ssh_agent::LIST_WAIT,
        cancellation,
    };
    Agent::at(profile.agent_path.as_deref())
        .and_then(|agent| agent.ensure_key(&key, wait).map(|()| agent))
        .map(|agent| (agent, key))
        .map_err(|failure| agent_failure(profile, failure))
}

/// Входит на сервер подписью агента. Отказ агента и отказ сервера — разные
/// причины.
fn login_with_agent(
    session: &Session,
    profile: &ServerProfile,
    offers: Option<&[LoginKind]>,
    agent: &Agent,
    key: &[u8],
    wait: Wait<'_>,
) -> Result<(), String> {
    agent_login::login(session, &profile.username, key, agent, wait).map_err(
        |failure| match failure {
            LoginFailure::Agent(failure) => agent_failure(profile, failure),
            LoginFailure::Server(error) => {
                ConnectionFailure::during_login(profile, offers, &error).into_error()
            }
        },
    )
}

/// Входит на сервер паролем или ключом из файла. Отказ сервера, негодный
/// файл ключа и связь, пропавшая посреди входа, возвращаются причиной сбоя
/// подключения со своим шагом. `offers` — что сервер принимает, если он сказал.
fn authenticate(
    session: &Session,
    profile: &ServerProfile,
    store: &Store,
    offers: Option<&[LoginKind]>,
) -> Result<(), String> {
    let rejected =
        |detail: String| ConnectionFailure::rejected(profile, offers, false, detail).into_error();
    /// Причина, если связь с сервером пропала; `None`, если сервер ответил.
    fn lost(error: &ssh2::Error, profile: &ServerProfile) -> Option<String> {
        let step = login_failure_step(error.code());
        matches!(step, ConnectionStep::Timeout | ConnectionStep::Handshake)
            .then(|| ConnectionFailure::new(step, profile, error.message()).into_error())
    }
    let nothing = || ConnectionFailure::new(ConnectionStep::NoSecret, profile, "").into_error();
    match profile.auth_method {
        AuthMethod::Password => {
            let password = store
                .get_secret(&profile.id, SecretKind::Password)?
                .ok_or_else(nothing)?;

            let takes = |kind| offers.is_none_or(|offers| offers.contains(&kind));
            let supports_password = takes(LoginKind::Password);
            let supports_kbdint = takes(LoginKind::KeyboardInteractive);

            let mut pwd_error = None;
            let mut kbd_error = None;

            if supports_password {
                if let Err(error) = session.userauth_password(&profile.username, &password) {
                    if let Some(reason) = lost(&error, profile) {
                        return Err(reason);
                    }
                    pwd_error = Some(error.message().to_string());
                }
            }

            let mut prompter = PasswordPrompter::new(&password);
            if !session.authenticated() && supports_kbdint {
                if let Err(error) =
                    session.userauth_keyboard_interactive(&profile.username, &mut prompter)
                {
                    if let Some(reason) = lost(&error, profile) {
                        return Err(reason);
                    }
                    kbd_error = Some(error.message().to_string());
                }
            }

            if !session.authenticated() {
                if let Some(question) = &prompter.mfa_prompt {
                    return Err(
                        ConnectionFailure::rejected(profile, offers, true, question).into_error()
                    );
                }

                let detail = match (pwd_error, kbd_error) {
                    (Some(pwd), Some(kbd)) if pwd == kbd => pwd,
                    (Some(pwd), Some(kbd)) => {
                        format!("password attempt: {pwd}; keyboard-interactive attempt: {kbd}")
                    }
                    (Some(pwd), None) => pwd,
                    (None, Some(kbd)) => kbd,
                    (None, None) => String::new(),
                };
                return Err(rejected(detail));
            }
        }
        AuthMethod::PrivateKey => {
            let key_path = expand_path(profile.key_path.as_deref().ok_or_else(nothing)?);
            // Файл открывается заранее, чтобы причину назвала система:
            // libssh2 о ненайденном и о закрытом файле говорит одно и то же.
            if let Err(error) = std::fs::File::open(&key_path) {
                return Err(ConnectionFailure::new(
                    ConnectionStep::PrivateKey,
                    profile,
                    format!("{}: {error}", key_path.display()),
                )
                .into_error());
            }
            let passphrase = store.get_secret(&profile.id, SecretKind::KeyPassphrase)?;
            session
                .userauth_pubkey_file(
                    &profile.username,
                    None,
                    &key_path,
                    passphrase.as_deref().map(|value| value.as_str()),
                )
                .map_err(|error| {
                    ConnectionFailure::during_login(profile, offers, &error).into_error()
                })?;
        }
        // Этот вход выполняет `login_with_agent`: ему нужны агент и срок.
        AuthMethod::Agent => return Err(nothing()),
    }
    if !session.authenticated() {
        return Err(rejected(String::new()));
    }
    Ok(())
}

/// Сверяет ключ сервера с `known_hosts`. Новый и изменившийся ключи молча не
/// принимаются: отпечатки отдаются интерфейсу, чтобы решил пользователь.
/// Отозванный ключ — обычная ошибка, решать там нечего.
fn verify_host_key(
    session: &Session,
    profile: &ServerProfile,
    store: &Store,
) -> Result<(), String> {
    let Some((key, key_type)) = session.host_key() else {
        return Err("The SSH server did not present a host key".to_string());
    };
    let known_hosts = KnownHosts::load(store.known_hosts_path()?)?;
    match known_hosts.verdict(&profile.host, profile.port, key) {
        Verdict::Trusted => Ok(()),
        Verdict::Unknown => Err(format!(
            "{HOST_KEY_UNKNOWN}{}",
            json!({
                "serverId": profile.id,
                "host": profile.host,
                "port": profile.port,
                "keyType": format!("{key_type:?}"),
                "fingerprint": fingerprint(key),
            })
        )),
        Verdict::Changed(previous) => Err(format!(
            "{HOST_KEY_MISMATCH}{}",
            json!({
                "serverId": profile.id,
                "host": profile.host,
                "port": profile.port,
                "keyType": format!("{key_type:?}"),
                "oldFingerprints": previous,
                "newFingerprint": fingerprint(key),
            })
        )),
        Verdict::Revoked => Err(format!(
            "The host key of {} is marked as revoked in ~/.ssh/known_hosts, so servmgrbox does not connect. Key: {}",
            profile.host,
            fingerprint(key)
        )),
    }
}

/// Просит у сервера ключ того типа, который уже записан в `known_hosts`.
/// Вызывается до рукопожатия.
fn prefer_known_key_types(
    session: &Session,
    profile: &ServerProfile,
    store: &Store,
) -> Result<(), String> {
    let failed = |error| format!("Could not choose the SSH host key type: {error}");
    let supported = session
        .supported_algs(MethodType::HostKey)
        .map_err(failed)?;
    let algorithms = KnownHosts::load(store.known_hosts_path()?)?.preferred_algorithms(
        &profile.host,
        profile.port,
        &supported,
    );
    session
        .method_pref(MethodType::HostKey, &algorithms.join(","))
        .map_err(failed)
}

/// Снова подключается к узлу, о ключе которого спросили пользователя, и
/// возвращает этот ключ. Узел ищется в цепочке промежуточных серверов профиля.
/// Если отпечаток уже не тот, что видел пользователь, это ошибка.
fn confirmed_host_key(
    store: &Store,
    server_id: &str,
    expected_host: &str,
    expected_port: u16,
    expected_fingerprint: &str,
) -> Result<Vec<u8>, String> {
    let mut chain = vec![store.get_server(server_id)?];
    while let Some(next) = chain.last().and_then(|node| node.jump_host_id.clone()) {
        if chain.iter().any(|node| node.id == next) {
            return Err("Bastion profiles contain a connection cycle".to_string());
        }
        chain.push(store.get_server(&next)?);
    }
    let mut presented = None;
    // Адреса могут повторяться: `127.0.0.1:22` бывает и у цели, и у
    // промежуточного сервера. Соединение идёт с дальнего конца цепочки, и
    // вопросы задаются в том же порядке.
    for node in chain
        .iter()
        .rev()
        .filter(|node| node.host == expected_host && node.port == expected_port)
    {
        // На самом узле вход не выполняется, а промежуточные до него
        // `open_session` проверяет как обычно.
        let mut visited = vec![node.id.clone()];
        let (session, _) = open_session(node, None, store, &mut visited, Entry::Fresh, None)?;
        let Some((key, _)) = session.host_key() else {
            return Err("The SSH server did not present a host key".to_string());
        };
        let shown = fingerprint(key);
        if shown == expected_fingerprint {
            return Ok(key.to_vec());
        }
        presented = Some(shown);
    }
    Err(match presented {
        Some(presented) => format!(
            "The SSH host key for {expected_host} changed again. Expected {expected_fingerprint}, but the server now presents {presented}. Connect again to review it."
        ),
        None => "The SSH host-key prompt no longer matches this bastion chain".to_string(),
    })
}

/// Записывает ключ, который пользователь принял при первом знакомстве.
pub fn accept_host_key(
    store: &Store,
    server_id: &str,
    host: &str,
    port: u16,
    fingerprint: &str,
) -> Result<(), String> {
    let key = confirmed_host_key(store, server_id, host, port, fingerprint)?;
    KnownHosts::accept(store.known_hosts_path()?, host, port, &key)
}

/// Заменяет прежние ключи узла ключом, с которым согласился пользователь.
pub fn replace_host_key(
    store: &Store,
    server_id: &str,
    host: &str,
    port: u16,
    fingerprint: &str,
) -> Result<(), String> {
    let key = confirmed_host_key(store, server_id, host, port, fingerprint)?;
    KnownHosts::replace(store.known_hosts_path()?, host, port, &key)
}

/// Выполняет чтение или короткое действие на соединении экранов. Соединение
/// открывается при первом обращении и держится до отключения сервера.
pub fn with_client<T, F>(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
    operation: F,
) -> Result<T, String>
where
    F: FnOnce(&mut SshClient, &ServerProfile) -> Result<T, String>,
{
    with_cached_client(
        store,
        server_id,
        ConnectionUse::Screens,
        operation_id,
        operation,
    )
}

/// Выполняет долгую работу на отдельном соединении сервера: пока она идёт,
/// экраны того же сервера продолжают читать и действовать. Две долгие команды
/// одного сервера ждут друг друга.
pub fn with_long_work_client<T, F>(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
    operation: F,
) -> Result<T, String>
where
    F: FnOnce(&mut SshClient, &ServerProfile) -> Result<T, String>,
{
    with_cached_client(
        store,
        server_id,
        ConnectionUse::LongWork,
        operation_id,
        operation,
    )
}

/// Выполняет команду, которую написал пользователь, на её собственном
/// соединении: срока у неё нет.
pub(crate) fn with_command_client<T, F>(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
    operation: F,
) -> Result<T, String>
where
    F: FnOnce(&mut SshClient, &ServerProfile) -> Result<T, String>,
{
    with_cached_client(
        store,
        server_id,
        ConnectionUse::Commands,
        operation_id,
        operation,
    )
}

/// Берёт соединение сервера для этого назначения, проверяет, что оно живо,
/// и выполняет на нём операцию. Отменённая операция отвечает
/// `OPERATION_CANCELLED`, если не начала замену на сервере.
fn with_cached_client<T, F>(
    store: &Store,
    server_id: &str,
    purpose: ConnectionUse,
    operation_id: Option<&str>,
    operation: F,
) -> Result<T, String>
where
    F: FnOnce(&mut SshClient, &ServerProfile) -> Result<T, String>,
{
    let profile = store.get_server(server_id)?;
    let operation_handle = begin_operation(operation_id);
    let mut last_error = None;
    let mut connected_client = None;
    let profile_key = profile_key(&profile);
    for attempt in 0..2 {
        if let Err(error) =
            ensure_not_cancelled(operation_handle.as_ref().map(|handle| &handle.cancelled))
        {
            finish_operation(operation_handle);
            return Err(error);
        }
        match cached_client(
            store,
            server_id,
            purpose,
            &profile,
            operation_handle.as_ref().map(|handle| &handle.cancelled),
        ) {
            Ok((client, reused)) => {
                if reused {
                    let usable = {
                        let mut client_guard = match lock_client(
                            &client,
                            operation_handle.as_ref().map(|handle| &handle.cancelled),
                        ) {
                            Ok(client) => client,
                            Err(error) => {
                                finish_operation(operation_handle);
                                return Err(error);
                            }
                        };
                        client_guard.set_cancellation(
                            operation_handle
                                .as_ref()
                                .map(|handle| handle.cancelled.clone()),
                        );
                        let usable = client_guard
                            .exec_with_input_limited_timeout(
                                ":",
                                None,
                                Some(1024),
                                CONNECTION_PROBE_TIMEOUT,
                            )
                            .is_ok_and(|output| output.exit_code == 0);
                        client_guard.clear_cancellation();
                        usable
                    };
                    if !usable {
                        invalidate_cached(server_id, purpose, &profile_key, &client);
                        last_error =
                            Some("The cached SSH connection is no longer usable".to_string());
                        if attempt == 0 {
                            continue;
                        }
                        break;
                    }
                }
                connected_client = Some(client);
                break;
            }
            Err(error) => {
                last_error = Some(error);
                if attempt == 0
                    && last_error
                        .as_deref()
                        .is_some_and(is_retryable_connection_error)
                {
                    thread::sleep(Duration::from_millis(220));
                } else {
                    break;
                }
            }
        }
    }
    let Some(client) = connected_client else {
        finish_operation(operation_handle);
        return Err(last_error.unwrap_or_else(|| "SSH connection failed".to_string()));
    };
    let (result, connection_usable) = {
        let mut client_guard = match lock_client(
            &client,
            operation_handle.as_ref().map(|handle| &handle.cancelled),
        ) {
            Ok(client) => client,
            Err(error) => {
                finish_operation(operation_handle);
                return Err(error);
            }
        };
        client_guard.set_cancellation(
            operation_handle
                .as_ref()
                .map(|handle| handle.cancelled.clone()),
        );
        client_guard.take_committed();
        let result = operation(&mut client_guard, &profile);
        client_guard.clear_cancellation();
        // Если операция начала замену на сервере, отмена уже ничего не
        // отменит: вызывающий должен узнать, чем замена закончилась.
        let committed = client_guard.take_committed();
        let result = settle(
            result,
            committed,
            operation_handle.as_ref().map(|handle| &handle.cancelled),
        );
        let connection_usable = result.is_ok()
            || matches!(&result, Err(error) if error == OPERATION_CANCELLED)
            || client_guard.connection_is_usable();
        (result, connection_usable)
    };
    match &result {
        Err(_) if !connection_usable => {
            invalidate_cached(server_id, purpose, &profile_key, &client);
        }
        Ok(_) => {
            let _ = store.mark_connected(server_id);
        }
        _ => {}
    }
    finish_operation(operation_handle);
    result
}

/// Стоит ли сразу попробовать подключиться ещё раз. Отказ во входе и негодный
/// ключ повтором не исправить, а сервер считает неудачные входы.
fn is_retryable_connection_error(error: &str) -> bool {
    if let Some(failure) = ConnectionFailure::parse(error) {
        return !failure.step.needs_user();
    }
    let error = error.to_ascii_lowercase();
    !["host_key_", "master_password_", "marked as revoked"]
        .iter()
        .any(|message| error.contains(message))
}

pub fn cancel_operation(operation_id: &str) -> Result<(), String> {
    let mut states = operations()
        .lock()
        .map_err(|_| "SSH operation lock was poisoned".to_string())?;
    prune_pending_cancellations(&mut states);
    let state = states
        .entry(operation_id.to_string())
        .or_insert_with(|| OperationState {
            cancelled: Arc::new(AtomicBool::new(false)),
            pending_since: Some(Instant::now()),
            started: None,
        });
    state.cancelled.store(true, Ordering::SeqCst);
    prune_pending_cancellations(&mut states);
    Ok(())
}

/// Закрывает оба соединения сервера. Соединение, занятое командой, из кэша
/// убирается, но не рвётся: команда доходит до конца, и только потом оно
/// закрывается. Изменяющую команду нельзя обрывать на полпути.
pub fn disconnect_server(server_id: &str) -> Result<(), String> {
    let clients = connections()
        .lock()
        .map_err(|_| "SSH connection lock was poisoned".to_string())?
        .take_server(server_id);
    disconnect_idle(clients);
    Ok(())
}

/// Рвёт свободные соединения. Занятое закроется само, когда команда отпустит
/// последнюю ссылку на него.
fn disconnect_idle(clients: Vec<Arc<Mutex<SshClient>>>) {
    for client in clients {
        if let Ok(client) = client.try_lock() {
            let _ = client.disconnect();
        }
    }
}

pub(crate) fn begin_operation(operation_id: Option<&str>) -> Option<OperationHandle> {
    let id = operation_id?.to_string();
    let cancelled = if let Ok(mut states) = operations().lock() {
        let state = states.entry(id.clone()).or_insert_with(|| OperationState {
            cancelled: Arc::new(AtomicBool::new(false)),
            pending_since: None,
            started: None,
        });
        state.pending_since = None;
        state.started = Some((SystemTime::now(), Instant::now()));
        state.cancelled.clone()
    } else {
        Arc::new(AtomicBool::new(false))
    };
    Some(OperationHandle { id, cancelled })
}

/// Идёт ли операция, начатая не позже `moment`. Операция, пережившая сон
/// компьютера, не считается: её соединение, скорее всего, потеряно, и ради неё
/// нельзя держать хранилище паролей открытым.
pub(crate) fn operation_running_since(moment: SystemTime) -> bool {
    operations().lock().is_ok_and(|states| {
        states
            .values()
            .filter_map(|state| state.started)
            .any(|started| holds(started, moment, SystemTime::now(), Instant::now()))
    })
}

/// Началась ли операция не позже `moment` и не спал ли компьютер с её начала.
fn holds(
    (wall, awake): (SystemTime, Instant),
    moment: SystemTime,
    now_wall: SystemTime,
    now_awake: Instant,
) -> bool {
    let slept = now_wall
        .duration_since(wall)
        .unwrap_or_default()
        .saturating_sub(now_awake.saturating_duration_since(awake));
    wall <= moment && slept < SLEEP_NOTICED
}

/// Заканчивает операцию: снимает её с учёта.
pub(crate) fn finish_operation(operation: Option<OperationHandle>) {
    drop(operation);
}

impl Drop for OperationHandle {
    /// Операция снимается с учёта и тогда, когда её оборвала паника: иначе она
    /// считалась бы идущей и не давала бы запереться хранилищу паролей.
    fn drop(&mut self) {
        let mut states = operations().lock().unwrap_or_else(PoisonError::into_inner);
        if states
            .get(&self.id)
            .is_some_and(|state| Arc::ptr_eq(&state.cancelled, &self.cancelled))
        {
            states.remove(&self.id);
        }
    }
}

fn prune_pending_cancellations(states: &mut HashMap<String, OperationState>) {
    let now = Instant::now();
    states.retain(|_, state| {
        state
            .pending_since
            .is_none_or(|created| now.duration_since(created) < PENDING_CANCELLATION_TTL)
    });

    let pending_count = states
        .values()
        .filter(|state| state.pending_since.is_some())
        .count();
    if pending_count <= MAX_PENDING_CANCELLATIONS {
        return;
    }
    let mut pending = states
        .iter()
        .filter_map(|(id, state)| state.pending_since.map(|created| (id.clone(), created)))
        .collect::<Vec<_>>();
    pending.sort_unstable_by_key(|(_, created)| *created);
    for (id, _) in pending
        .into_iter()
        .take(pending_count - MAX_PENDING_CANCELLATIONS)
    {
        states.remove(&id);
    }
}

/// Решает, что вернуть вызывающему после операции. Отменённая операция
/// отвечает «отменено», даже если успела завершиться: её результат никому не
/// нужен. Исключение — операция, начавшая замену на сервере (`committed`):
/// замену уже не отменить, и вызывающий обязан узнать, чем она закончилась.
fn settle<T>(
    result: Result<T, String>,
    committed: bool,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<T, String> {
    let value = result?;
    if !committed {
        ensure_not_cancelled(cancellation)?;
    }
    Ok(value)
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

pub(crate) fn ensure_not_cancelled(cancellation: Option<&Arc<AtomicBool>>) -> Result<(), String> {
    if cancellation.is_some_and(|value| value.load(Ordering::SeqCst)) {
        Err(OPERATION_CANCELLED.to_string())
    } else {
        Ok(())
    }
}

/// Есть ли чем войти на этот сервер заново: доступны ли секреты его и
/// промежуточных серверов, а при входе через агент — есть ли у агента ключ.
/// Ошибка — просьба отпереть хранилище или причина с агентом. Подписи у агента
/// не просит: лишний запрос подтверждения ничего бы не обещал.
///
/// Спрашивают об этом до изменения, которое проверяется новым входом. Соединение
/// могло открыться раньше, чем хранилище заперли, и тогда проверка не удалась бы
/// уже после изменения.
pub(crate) fn ensure_login_secrets(profile: &ServerProfile, store: &Store) -> Result<(), String> {
    let mut visited = Vec::new();
    let mut next = Some(profile.clone());
    while let Some(profile) = next.filter(|profile| !visited.contains(&profile.id)) {
        match profile.auth_method {
            AuthMethod::Password => {
                store.get_secret(&profile.id, SecretKind::Password)?;
            }
            AuthMethod::PrivateKey => {
                store.get_secret(&profile.id, SecretKind::KeyPassphrase)?;
            }
            AuthMethod::Agent => {
                ready_agent(&profile, None)?;
            }
        }
        next = profile
            .jump_host_id
            .as_deref()
            .map(|id| store.get_server(id))
            .transpose()?;
        visited.push(profile.id);
    }
    Ok(())
}

/// То, от чего зависит соединение: сменилось — прежнее уже не годится.
pub(crate) fn profile_key(profile: &ServerProfile) -> String {
    // Имя ключа меняет агент, а ключ от этого остаётся тем же.
    let agent_key = profile.agent_key.as_deref().unwrap_or_default();
    let agent_key = agent_key.split(' ').nth(1).unwrap_or_default();
    format!(
        "{}:{}:{}:{:?}:{}:{agent_key}:{}:{}",
        profile.host,
        profile.port,
        profile.username,
        profile.auth_method,
        profile.key_path.as_deref().unwrap_or_default(),
        profile.agent_path.as_deref().unwrap_or_default(),
        profile.jump_host_id.as_deref().unwrap_or_default()
    )
}

/// Соединение сервера для этого назначения: из кэша или новое. Второе значение
/// говорит, что соединение взято из кэша и его надо проверить перед работой.
fn cached_client(
    store: &Store,
    server_id: &str,
    purpose: ConnectionUse,
    profile: &ServerProfile,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<(Arc<Mutex<SshClient>>, bool), String> {
    let key = profile_key(profile);
    if let Some(client) = connections()
        .lock()
        .map_err(|_| "SSH connection lock was poisoned".to_string())?
        .reusable(server_id, purpose, &key)
    {
        return Ok((client, true));
    }
    let client = Arc::new(Mutex::new(SshClient::connect_with_cancellation(
        profile,
        cancellation,
        store,
    )?));
    connections()
        .lock()
        .map_err(|_| "SSH connection lock was poisoned".to_string())?
        .remember(server_id, purpose, key, client.clone());
    Ok((client, false))
}

fn lock_client<'a>(
    client: &'a Arc<Mutex<SshClient>>,
    cancellation: Option<&Arc<AtomicBool>>,
) -> Result<std::sync::MutexGuard<'a, SshClient>, String> {
    loop {
        ensure_not_cancelled(cancellation)?;
        match client.try_lock() {
            Ok(client) => return Ok(client),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(25)),
            Err(TryLockError::Poisoned(_)) => {
                return Err("SSH connection lock was poisoned".to_string())
            }
        }
    }
}

/// Убирает из кэша соединение, которое перестало отвечать, если его ещё не
/// заменили новым.
fn invalidate_cached(
    server_id: &str,
    purpose: ConnectionUse,
    expected_profile_key: &str,
    expected_client: &Arc<Mutex<SshClient>>,
) {
    if let Ok(mut clients) = connections().lock() {
        clients.forget(server_id, purpose, expected_profile_key, expected_client);
    }
}

/// Служебные маркеры, которых не должно быть в тексте ошибок, собранном из
/// вывода сервера. Иначе взломанный сервер подделал бы их в stderr любой
/// упавшей команды и вмешался в запрос пароля или проверку ключа хоста.
const CONTROL_MARKERS: [&str; 26] = [
    HOST_KEY_MISMATCH,
    HOST_KEY_UNKNOWN,
    CONNECTION_FAILED,
    FILE_FAILED,
    SERVICE_FAILED,
    CONTAINER_FAILED,
    COMPOSE_FAILED,
    CRON_FAILED,
    KEY_FAILED,
    FIREWALL_FAILED,
    ACCOUNT_FAILED,
    PACKAGE_FAILED,
    TUNNEL_FAILED,
    COMMAND_FAILED,
    PROCESS_FAILED,
    POWER_FAILED,
    CLEANUP_FAILED,
    SECURITY_FAILED,
    TERMINAL_FAILED,
    LOG_FAILED,
    SERVER_FAILED,
    CREDENTIAL_FAILED,
    SERVER_LIST_FAILED,
    "MASTER_PASSWORD_REQUIRED:",
    "MASTER_PASSWORD_SETUP_REQUIRED:",
    "MASTER_PASSWORD_INVALID:",
];

/// Убирает из текста сервера служебные пометки. Пометка отрезается сразу, как
/// только набралась в конце результата, поэтому пометка, вложенная в другую,
/// не собирает ту заново. Проход один: повторять замену, пока есть что убирать,
/// нельзя — мегабайты вложенных пометок от сервера заняли бы часы.
pub(crate) fn sanitize_remote_message(message: &str) -> String {
    let mut sanitized = String::with_capacity(message.len());
    for character in message.chars() {
        sanitized.push(character);
        // Все пометки кончаются двоеточием: остальные знаки проверять незачем.
        if character != ':' {
            continue;
        }
        if let Some(marker) = CONTROL_MARKERS
            .iter()
            .find(|marker| sanitized.ends_with(**marker))
        {
            sanitized.truncate(sanitized.len() - marker.len());
        }
    }
    sanitized
}

pub fn command_error(output: &ExecOutput) -> String {
    let message = sanitize_remote_message(output.stderr.trim());
    if !message.is_empty() {
        return message;
    }
    let stdout = sanitize_remote_message(output.stdout.trim());
    if !stdout.is_empty() {
        return stdout;
    }
    match output.exit_code {
        126 => "The remote program exists but could not be executed (exit status 126). Check its permissions and architecture.".to_string(),
        127 => "The remote command was not found (exit status 127). The required program may not be installed or available in PATH.".to_string(),
        130 => "The remote command was interrupted (exit status 130).".to_string(),
        137 => "The remote command was killed, commonly because the system ran out of memory (exit status 137).".to_string(),
        143 => "The remote command was terminated (exit status 143).".to_string(),
        status => format!("The remote command failed with exit status {status} and returned no diagnostic output."),
    }
}

pub(crate) fn bounded_output(mut value: String) -> String {
    if value.len() <= MAX_LOG_OUTPUT_BYTES {
        return value;
    }
    let mut boundary = MAX_LOG_OUTPUT_BYTES;
    while !value.is_char_boundary(boundary) {
        boundary -= 1;
    }
    value.truncate(boundary);
    value.push_str("\n\n[Output truncated at 1 MB by servmgrbox]");
    value
}

/// Похож ли вывод на отказ в правах. Годится для собственных проб приложения
/// и для чтения, которое можно повторить: в выводе изменяющей команды эти
/// слова могла напечатать чужая программа.
pub(crate) fn is_permission_error(output: &ExecOutput) -> bool {
    let message = format!("{}\n{}", output.stderr, output.stdout).to_ascii_lowercase();
    is_permission_message(&message)
}

/// То же, что `is_permission_error`, для готового текста ошибки.
pub(crate) fn is_permission_message(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        "permission denied",
        "insufficient permissions",
        "operation not permitted",
        "not authorized",
        "access denied",
        "must be root",
    ]
    .iter()
    .any(|pattern| message.contains(pattern))
}

pub(crate) fn posix_script_command(command: &str, arguments: &[&str]) -> String {
    let arguments = arguments
        .iter()
        .map(|argument| quote_shell(argument))
        .collect::<Vec<_>>()
        .join(" ");
    if arguments.is_empty() {
        command.to_string()
    } else {
        format!("{command} -- {arguments}")
    }
}

fn execute_posix_script_bounded(
    client: &mut SshClient,
    command: &str,
    script: &[u8],
    max_output_bytes: usize,
    idle_timeout: Duration,
) -> Result<String, String> {
    let output = client.exec_with_input_limited_timeout(
        command,
        Some(script),
        Some(max_output_bytes.saturating_add(1)),
        idle_timeout,
    )?;
    validate_script_output(output, max_output_bytes)
}

/// Ошибка, если вывод скрипта больше предела: его остаток отброшен.
fn ensure_output_fits(output: &ExecOutput, max_output_bytes: usize) -> Result<(), String> {
    if output.stdout.len() > max_output_bytes || output.stderr.len() > max_output_bytes {
        return Err(format!(
            "Remote script output exceeded the {max_output_bytes} byte limit"
        ));
    }
    Ok(())
}

/// Возвращает stdout скрипта. Ошибка — ненулевой код и вывод сверх предела.
pub(crate) fn validate_script_output(
    output: ExecOutput,
    max_output_bytes: usize,
) -> Result<String, String> {
    ensure_output_fits(&output, max_output_bytes)?;
    if output.exit_code == 0 {
        Ok(output.stdout)
    } else {
        Err(command_error(&output))
    }
}

pub fn quote_shell(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Проверяет имя службы systemd перед подстановкой в команду.
/// Проверяет имя юнита systemd до того, как оно попадёт в команду. Знаки —
/// только те, из которых systemd сам составляет имена; дефис в начале
/// запрещён, потому что systemctl и journalctl прочли бы такое имя как свой
/// параметр.
pub(crate) fn validate_unit_name(value: &str) -> Result<(), String> {
    let allowed = |character: char| {
        character.is_ascii_alphanumeric() || matches!(character, ':' | '_' | '.' | '@' | '\\' | '-')
    };
    if value.is_empty()
        || value.len() > 255
        || value.starts_with('-')
        || !value.chars().all(allowed)
    {
        return Err("Invalid systemd service name".to_string());
    }
    Ok(())
}

pub fn expand_path(value: &str) -> PathBuf {
    if let Some(rest) = value.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(value)
}

/// Скрипт, который выясняет, что есть на сервере.
const CAPABILITIES_SCRIPT: &str = include_str!("scripts/capabilities.sh");
/// Предел вывода `CAPABILITIES_SCRIPT`: в нём десяток коротких строк.
const MAX_CAPABILITIES_OUTPUT_BYTES: usize = 16 * 1024;

/// Выясняет, что есть на сервере, и запоминает ответ у соединения: второй раз
/// сервер не спрашивается. Ничего на сервере не меняет. Код выхода пробы
/// подключению не мешает: чего она не выяснила, то считается отсутствующим, а
/// терминал нужен и на сервере с испорченным окружением.
pub fn detect_capabilities(client: &mut SshClient) -> Result<ServerCapabilities, String> {
    if let Some(capabilities) = client.capabilities.as_ref() {
        return Ok(capabilities.clone());
    }
    let probe = client.exec_posix_survey(CAPABILITIES_SCRIPT, MAX_CAPABILITIES_OUTPUT_BYTES)?;
    let capabilities = parse_capabilities_probe(&probe.stdout);
    client.capabilities = Some(capabilities.clone());
    Ok(capabilities)
}

/// Разбирает вывод `CAPABILITIES_SCRIPT`. Чего в выводе нет, того на сервере
/// нет; заглушек вместо неизвестного не подставляет.
pub(crate) fn parse_capabilities_probe(probe: &str) -> ServerCapabilities {
    let mut distro = None;
    let mut architecture = None;
    let mut systemd = false;
    let mut docker = false;
    let mut podman = false;
    let mut sudo = false;
    let mut journalctl = false;
    let mut logread = false;
    let mut cron = false;
    let mut root = false;
    let mut coreutils_variant = "POSIX/other".to_string();
    let mut package_manager = None;
    for line in probe.lines() {
        let Some((field, value)) = line.split_once('\t') else {
            continue;
        };
        match field {
            "distro" if !value.trim().is_empty() => distro = Some(value.trim().to_string()),
            "architecture" if !value.trim().is_empty() => {
                architecture = Some(value.trim().to_string())
            }
            "command" => match value.trim() {
                "systemctl" => systemd = true,
                "docker" => docker = true,
                "podman" => podman = true,
                "sudo" => sudo = true,
                "journalctl" => journalctl = true,
                "crontab" => cron = true,
                _ => {}
            },
            "root" => root = value.trim() == "true",
            "logread" => logread = value.trim() == "true",
            "coreutils" if !value.trim().is_empty() => coreutils_variant = value.trim().to_string(),
            "packageManager" if !value.trim().is_empty() => {
                package_manager = Some(value.trim().to_string())
            }
            _ => {}
        }
    }
    ServerCapabilities {
        distro,
        package_manager,
        init_system: if systemd {
            Some("systemd".to_string())
        } else {
            None
        },
        systemd,
        docker,
        podman,
        sudo,
        journalctl,
        logread,
        cron,
        architecture,
        coreutils_variant,
        root,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// О паузе сказано, только если вход недавно отклоняли и соединение закрыто:
    /// несовпавшие алгоритмы и молчание с ней не связаны.
    #[test]
    fn a_closed_connection_is_a_penalty_only_after_a_rejection() {
        for code in [-2, -7, -13, -43] {
            let step = |rejected| handshake_failure_step(ErrorCode::Session(code), rejected);
            assert_eq!(step(true), ConnectionStep::Penalized, "{code}");
            assert_eq!(step(false), ConnectionStep::Handshake, "{code}");
        }
        for code in [-5, -9, -30] {
            let step = handshake_failure_step(ErrorCode::Session(code), true);
            assert_eq!(step, ConnectionStep::Handshake, "{code}");
        }
    }

    /// Вывод пробы возможностей на Debian с systemd и Docker.
    #[test]
    fn capabilities_are_read_from_the_probe() {
        let probe = "distro\tDebian GNU/Linux 12 (bookworm)\narchitecture\tx86_64\ncommand\tsystemctl\ncommand\tdocker\ncommand\tsudo\ncommand\tjournalctl\ncommand\tcrontab\nroot\tfalse\nlogread\tfalse\ncoreutils\tGNU\npackageManager\tapt-get\n";
        let capabilities = parse_capabilities_probe(probe);
        assert_eq!(
            capabilities.distro.as_deref(),
            Some("Debian GNU/Linux 12 (bookworm)")
        );
        assert_eq!(capabilities.architecture.as_deref(), Some("x86_64"));
        assert!(capabilities.systemd && capabilities.docker && capabilities.sudo);
        assert!(capabilities.journalctl && capabilities.cron);
        assert!(!capabilities.podman && !capabilities.root && !capabilities.logread);
        assert_eq!(capabilities.init_system.as_deref(), Some("systemd"));
        assert_eq!(capabilities.package_manager.as_deref(), Some("apt-get"));
        assert_eq!(capabilities.coreutils_variant, "GNU");
    }

    /// Чего сервер не назвал, то остаётся неизвестным, без слов-заглушек.
    #[test]
    fn capabilities_the_server_did_not_name_stay_unknown() {
        let capabilities =
            parse_capabilities_probe("distro\t\narchitecture\t\nroot\ttrue\npackageManager\t\n");
        assert_eq!(capabilities.distro, None);
        assert_eq!(capabilities.architecture, None);
        assert_eq!(capabilities.package_manager, None);
        assert_eq!(capabilities.init_system, None);
        assert!(capabilities.root && !capabilities.systemd);

        let nothing = parse_capabilities_probe("");
        assert_eq!(nothing.architecture, None);
        assert!(!nothing.root && !nothing.cron);
    }

    /// Строка без табуляции и незнакомый ключ не мешают разбору остального.
    #[test]
    fn capabilities_survive_lines_they_do_not_know() {
        let capabilities = parse_capabilities_probe(
            "motd: welcome\nfuture\tvalue\ncommand\tpodman\ncommand\tunknown-tool\narchitecture\taarch64\n",
        );
        assert!(capabilities.podman);
        assert_eq!(capabilities.architecture.as_deref(), Some("aarch64"));
    }

    /// Хранилище паролей удерживает только работа, начатая до срока и не
    /// пережившая сон компьютера: во сне настенные часы идут, а вторые стоят.
    #[test]
    fn work_that_slept_does_not_hold_the_vault() {
        let (wall, awake) = (SystemTime::now(), Instant::now());
        let minute = Duration::from_secs(60);
        let later = |slept: Duration| (wall + minute * 10 + slept, awake + minute * 10);
        let (now_wall, now_awake) = later(Duration::ZERO);
        assert!(holds((wall, awake), wall, now_wall, now_awake));
        assert!(!holds((wall, awake), wall - minute, now_wall, now_awake));
        let (now_wall, now_awake) = later(minute * 90);
        assert!(!holds((wall, awake), wall, now_wall, now_awake));
        // Часы перевели назад: это не сон.
        assert!(holds((wall, awake), wall, wall - minute, now_awake));
    }

    /// Операция видна, пока идёт; пришедшая заранее отмена операцией не считается.
    #[test]
    fn a_running_operation_is_seen_until_it_ends() {
        let id = uuid::Uuid::new_v4().to_string();
        let before = SystemTime::now() - Duration::from_secs(5);
        cancel_operation(&id).unwrap();
        assert!(operations().lock().unwrap()[&id].started.is_none());
        let operation = begin_operation(Some(&id));
        assert!(operations().lock().unwrap()[&id]
            .started
            .is_some_and(|(wall, _)| wall > before));
        assert!(operation_running_since(SystemTime::now()));
        finish_operation(operation);
        assert!(!operations().lock().unwrap().contains_key(&id));
        let crashed = std::panic::catch_unwind(|| {
            let _operation = begin_operation(Some(&id));
            panic!("a crash inside an operation");
        });
        assert!(crashed.is_err());
        assert!(!operations().lock().unwrap().contains_key(&id));
    }

    /// Способы входа берутся из ответа сервера кодами: незнакомые слова до
    /// интерфейса не доходят, а молчание сервера значит «неизвестно».
    #[test]
    fn login_kinds_are_known_words_only() {
        use LoginKind::{KeyboardInteractive, Password, PublicKey};
        assert_eq!(login_kinds(""), None);
        assert_eq!(
            login_kinds("publickey, password"),
            Some(vec![PublicKey, Password])
        );
        assert_eq!(login_kinds("gssapi-with-mic,<b>x</b>"), Some(Vec::new()));
        for method in [
            AuthMethod::Password,
            AuthMethod::PrivateKey,
            AuthMethod::Agent,
        ] {
            let by_key = method != AuthMethod::Password;
            assert!(is_accepted(&method, None), "the server said nothing");
            assert!(!is_accepted(&method, Some(&[])));
            assert_eq!(is_accepted(&method, Some(&[PublicKey])), by_key);
            assert_eq!(is_accepted(&method, Some(&[Password])), !by_key);
            assert_eq!(is_accepted(&method, Some(&[KeyboardInteractive])), !by_key);
        }
    }

    /// Причина отказа говорит, чем входили, переживает дорогу строкой, а у
    /// других шагов этих сведений нет.
    #[test]
    fn a_rejection_tells_the_attempt() {
        let mut profile = ServerProfile {
            id: "gate".to_string(),
            username: "anna".to_string(),
            auth_method: AuthMethod::PrivateKey,
            key_path: Some("~/.ssh/work".to_string()),
            ..failing_profile("gate")
        };
        let error =
            ConnectionFailure::rejected(&profile, Some(&[LoginKind::Password]), false, "no")
                .into_error();
        let login = ConnectionFailure::parse(&error).unwrap().login.unwrap();
        assert_eq!(
            (login.server_id.as_str(), login.username.as_str()),
            ("gate", "anna")
        );
        assert_eq!(login.key.as_deref(), Some("~/.ssh/work"));
        assert_eq!(login.offers, Some(vec![LoginKind::Password]));
        profile.auth_method = AuthMethod::Password;
        let failure = ConnectionFailure::rejected(&profile, None, true, "Code:");
        let login = failure.login.unwrap();
        assert!(login.second_factor && login.key.is_none() && login.offers.is_none());
        assert_eq!(
            ConnectionFailure::new(ConnectionStep::Timeout, &profile, "").login,
            None
        );
    }

    /// Отмена скрывает результат операции, пока та не начала замену на
    /// сервере; после этого вызывающий получает настоящий исход.
    #[test]
    fn a_cancelled_operation_reports_cancellation_unless_it_started_the_swap() {
        let cancelled = Arc::new(AtomicBool::new(true));
        let running = Arc::new(AtomicBool::new(false));

        // Отмена до начала замены: результат отбрасывается.
        assert_eq!(
            settle(Ok("saved"), false, Some(&cancelled)),
            Err(OPERATION_CANCELLED.to_string())
        );
        // Замена началась: вызывающий получает настоящий исход.
        assert_eq!(settle(Ok("saved"), true, Some(&cancelled)), Ok("saved"));
        assert_eq!(
            settle::<&str>(Err("disk full".to_string()), true, Some(&cancelled)),
            Err("disk full".to_string())
        );
        // Без отмены пометка ничего не меняет.
        assert_eq!(settle(Ok("saved"), false, Some(&running)), Ok("saved"));
        assert_eq!(settle(Ok("saved"), false, None), Ok("saved"));
    }

    /// У экранов и у долгой работы разные соединения, и каждое берётся из кэша
    /// повторно.
    #[test]
    fn each_use_of_a_server_has_its_own_connection() {
        let mut cache = ConnectionCache::new();
        let screens = Arc::new(Mutex::new(1));
        let long_work = Arc::new(Mutex::new(2));
        cache.remember("a", ConnectionUse::Screens, "key".into(), screens.clone());
        cache.remember(
            "a",
            ConnectionUse::LongWork,
            "key".into(),
            long_work.clone(),
        );

        let found = |cache: &mut ConnectionCache<i32>, server: &str, purpose| {
            cache.reusable(server, purpose, "key")
        };
        assert!(Arc::ptr_eq(
            &found(&mut cache, "a", ConnectionUse::Screens).unwrap(),
            &screens
        ));
        assert!(Arc::ptr_eq(
            &found(&mut cache, "a", ConnectionUse::LongWork).unwrap(),
            &long_work
        ));
        assert!(found(&mut cache, "b", ConnectionUse::Screens).is_none());
    }

    /// Соединение, открытое с прежним адресом или входом, больше не выдаётся.
    #[test]
    fn a_connection_of_a_changed_profile_is_not_reused() {
        let mut cache = ConnectionCache::new();
        cache.remember(
            "a",
            ConnectionUse::Screens,
            "old".into(),
            Arc::new(Mutex::new(1)),
        );
        assert!(cache.reusable("a", ConnectionUse::Screens, "new").is_none());
        assert!(cache.reusable("a", ConnectionUse::Screens, "old").is_none());
    }

    /// Соединение, работа с которым оборвалась паникой, больше не берут: иначе
    /// сервер не отвечал бы до перезапуска приложения.
    #[test]
    fn a_connection_left_by_a_panic_is_not_reused() {
        let mut cache = ConnectionCache::new();
        let client = Arc::new(Mutex::new(1));
        cache.remember("a", ConnectionUse::Screens, "key".into(), client.clone());
        crate::crash::survive(|| {
            let _held = client.lock().unwrap();
            panic!("a test panic");
        });
        assert!(cache.reusable("a", ConnectionUse::Screens, "key").is_none());
        cache.remember(
            "a",
            ConnectionUse::Screens,
            "key".into(),
            Arc::new(Mutex::new(2)),
        );
        assert!(cache.reusable("a", ConnectionUse::Screens, "key").is_some());
    }

    /// Отказавшее соединение убирается, только если его ещё не заменили.
    #[test]
    fn only_the_same_connection_is_forgotten() {
        let mut cache = ConnectionCache::new();
        let broken = Arc::new(Mutex::new(1));
        let fresh = Arc::new(Mutex::new(2));
        cache.remember("a", ConnectionUse::Screens, "key".into(), fresh.clone());
        cache.forget("a", ConnectionUse::Screens, "key", &broken);
        assert!(cache.reusable("a", ConnectionUse::Screens, "key").is_some());
        cache.forget("a", ConnectionUse::LongWork, "key", &fresh);
        assert!(cache.reusable("a", ConnectionUse::Screens, "key").is_some());
        cache.forget("a", ConnectionUse::Screens, "key", &fresh);
        assert!(cache.reusable("a", ConnectionUse::Screens, "key").is_none());
    }

    /// Отключение сервера забирает оба его соединения и не трогает чужие.
    #[test]
    fn disconnecting_takes_both_connections_of_one_server() {
        let mut cache = ConnectionCache::new();
        for (server, purpose) in [
            ("a", ConnectionUse::Screens),
            ("a", ConnectionUse::LongWork),
            ("b", ConnectionUse::Screens),
        ] {
            cache.remember(server, purpose, "key".into(), Arc::new(Mutex::new(0)));
        }
        assert_eq!(cache.take_server("a").len(), 2);
        assert!(cache
            .reusable("a", ConnectionUse::LongWork, "key")
            .is_none());
        assert!(cache.reusable("b", ConnectionUse::Screens, "key").is_some());
    }

    /// Вопрос о ключе промежуточного сервера доходит до интерфейса, а обычная
    /// ошибка называет этот сервер.
    #[test]
    fn a_bastion_question_is_not_turned_into_plain_text() {
        for error in [
            "HOST_KEY_UNKNOWN:{}",
            "HOST_KEY_MISMATCH:{}",
            OPERATION_CANCELLED,
        ] {
            assert_eq!(through_bastion("gate", "web", error.to_string()), error);
        }
        assert_eq!(
            through_bastion("gate", "web", "refused".to_string()),
            "Could not connect through gate: refused"
        );
    }

    /// Профиль сервера для проверок причины сбоя.
    fn failing_profile(name: &str) -> ServerProfile {
        serde_json::from_value(json!({
            "id": name, "name": name, "host": format!("{name}.example.net"), "port": 2222,
            "username": "root", "authMethod": "password", "tags": [], "notes": "",
            "favorite": false, "createdAt": "", "updatedAt": "",
        }))
        .unwrap()
    }

    /// У каждого шага свой код, и причина читается из ошибки обратно целиком.
    #[test]
    fn every_step_of_a_failed_connection_has_its_code() {
        let profile = failing_profile("web");
        for (step, code) in [
            (ConnectionStep::Resolve, "resolve"),
            (ConnectionStep::Refused, "refused"),
            (ConnectionStep::Timeout, "timeout"),
            (ConnectionStep::Unreachable, "unreachable"),
            (ConnectionStep::Handshake, "handshake"),
            (ConnectionStep::Penalized, "penalized"),
            (ConnectionStep::Authentication, "authentication"),
            (ConnectionStep::PrivateKey, "privateKey"),
            (ConnectionStep::NoSecret, "noSecret"),
            (ConnectionStep::AgentUnavailable, "agentUnavailable"),
            (ConnectionStep::AgentKeyMissing, "agentKeyMissing"),
            (ConnectionStep::AgentRefused, "agentRefused"),
            (ConnectionStep::AgentSilent, "agentSilent"),
        ] {
            let error = ConnectionFailure::new(step, &profile, "detail").into_error();
            let payload: serde_json::Value =
                serde_json::from_str(error.strip_prefix(CONNECTION_FAILED).unwrap()).unwrap();
            assert_eq!(payload["step"], code);
            assert_eq!(payload["server"], "web");
            assert_eq!(payload["host"], "web.example.net");
            assert_eq!(payload["port"], 2222);
            assert_eq!(payload["detail"], "detail");
            assert!(payload["target"].is_null());
            let failure = ConnectionFailure::parse(&error).unwrap();
            assert_eq!(failure.step, step);
            assert!(failure.message.ends_with(": detail"), "{}", failure.message);
        }
        let silent = ConnectionFailure::new(ConnectionStep::Authentication, &profile, "");
        assert_eq!(silent.message, "Authentication was rejected by web");
    }

    /// Вид сбоя соединения берётся из кода ошибки системы; незнакомый вид
    /// кода не получает.
    #[test]
    fn the_kind_of_a_refused_connection_comes_from_the_system() {
        assert_eq!(
            connect_step(ErrorKind::ConnectionRefused),
            Some(ConnectionStep::Refused)
        );
        assert_eq!(
            connect_step(ErrorKind::TimedOut),
            Some(ConnectionStep::Timeout)
        );
        for kind in [
            ErrorKind::HostUnreachable,
            ErrorKind::NetworkUnreachable,
            ErrorKind::NetworkDown,
            ErrorKind::AddrNotAvailable,
        ] {
            assert_eq!(connect_step(kind), Some(ConnectionStep::Unreachable));
        }
        assert_eq!(connect_step(ErrorKind::PermissionDenied), None);
        assert_eq!(connect_step(ErrorKind::ConnectionReset), None);
    }

    /// Отказ сервера отличается кодом libssh2 от непрочитанного файла ключа и
    /// от связи, пропавшей посреди входа. Разрыв, о котором сервер сообщил
    /// сам, остаётся отказом: так sshd отвечает на исчерпанные попытки.
    #[test]
    fn only_an_answer_of_the_server_is_a_rejected_login() {
        for (code, step) in [
            (-16, ConnectionStep::PrivateKey),
            (-9, ConnectionStep::Timeout),
            (-30, ConnectionStep::Timeout),
            (-7, ConnectionStep::Handshake),
            (-43, ConnectionStep::Handshake),
            (-13, ConnectionStep::Authentication),
            (-18, ConnectionStep::Authentication),
            (-19, ConnectionStep::Authentication),
        ] {
            assert_eq!(login_failure_step(ErrorCode::Session(code)), step, "{code}");
        }
        assert_eq!(
            login_failure_step(ErrorCode::SFTP(16)),
            ConnectionStep::Authentication
        );
    }

    /// Текст отказа, составленный сервером, остаётся подробностью: он не
    /// меняет шаг, не начинает другую пометку и не подделывает причину.
    #[test]
    fn a_hostile_refusal_cannot_change_the_reason() {
        let profile = failing_profile("web");
        for hostile in [
            "HOST_KEY_UNKNOWN:{\"host\":\"evil\",\"port\":22,\"keyType\":\"x\",\"fingerprint\":\"y\"}",
            "MASTER_PASSWORD_REQUIRED: unlock",
            "\"}CONNECTION_FAILED:{\"step\":\"resolve\"}",
            "\",\"step\":\"resolve\",\"x\":\"",
            "line one\nHOST_KEY_MISMATCH:{}\n",
        ] {
            let error =
                ConnectionFailure::new(ConnectionStep::Authentication, &profile, hostile)
                    .into_error();
            assert!(error.starts_with(CONNECTION_FAILED));
            let failure = ConnectionFailure::parse(&error).unwrap();
            assert_eq!(failure.step, ConnectionStep::Authentication);
            assert_eq!(failure.detail, hostile);
            assert_eq!(failure.server, "web");
            // Через промежуточный сервер подробность тоже не превращается в вопрос.
            let relayed = through_bastion("web", "db", error);
            let failure = ConnectionFailure::parse(&relayed).unwrap();
            assert_eq!(failure.step, ConnectionStep::Authentication);
            assert_eq!(failure.detail, hostile);
        }
        // Пометка в выводе команды сервера причиной сбоя не становится.
        let stderr = sanitize_remote_message(
            "CONNECTION_FAILED:{\"step\":\"refused\",\"server\":\"x\",\"host\":\"x\",\"port\":1,\"detail\":\"\",\"target\":null,\"message\":\"\"}",
        );
        assert_eq!(ConnectionFailure::parse(&stderr), None);
        assert_eq!(ConnectionFailure::parse("CONNECTION_FAILED:not json"), None);
    }

    /// Пометка, вложенная в другую или собранная из кусков двух, после очистки
    /// не появляется снова: иначе сервер подделал бы её в stderr команды.
    #[test]
    fn a_nested_marker_does_not_survive_the_cleaning() {
        for marker in CONTROL_MARKERS {
            let (head, tail) = marker.split_at(4);
            for inner in CONTROL_MARKERS {
                let nested = format!("{head}{inner}{tail}{{}}");
                let twice = format!("{head}{head}{inner}{tail}{tail}{{}}");
                for text in [nested, twice] {
                    let cleaned = sanitize_remote_message(&text);
                    for left in CONTROL_MARKERS {
                        assert!(!cleaned.contains(left), "{text} became {cleaned}");
                    }
                }
            }
        }
        assert_eq!(sanitize_remote_message("plain: text"), "plain: text");
        assert!(CONTROL_MARKERS.iter().all(|marker| marker.ends_with(':')));
        // Мегабайты вложенных пометок не занимают приложение надолго.
        let deep = format!(
            "{}{}",
            "HOST_KEY_".repeat(300_000),
            "UNKNOWN:".repeat(300_000)
        );
        let began = Instant::now();
        assert_eq!(sanitize_remote_message(&deep), "");
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    /// Обычная ошибка не принимается за сбой подключения.
    #[test]
    fn an_ordinary_error_is_not_a_failed_connection() {
        assert_eq!(ConnectionFailure::parse("Could not reach x"), None);
    }

    /// Сбой на промежуточном сервере называет его, а не конечный, и помнит, к
    /// какому серверу из-за него не подключились; в цепочке — к последнему.
    #[test]
    fn a_failure_on_a_bastion_names_the_bastion() {
        let gate = failing_profile("gate");
        let error =
            ConnectionFailure::new(ConnectionStep::Authentication, &gate, "denied").into_error();
        let relayed = through_bastion("gate", "middle", error);
        let failure = ConnectionFailure::parse(&relayed).unwrap();
        assert_eq!(failure.server, "gate");
        assert_eq!(failure.host, "gate.example.net");
        assert_eq!(failure.target.as_deref(), Some("middle"));
        assert_eq!(
            failure.message,
            "Could not connect through gate: Authentication was rejected by gate: denied"
        );
        let twice = ConnectionFailure::parse(&through_bastion("middle", "web", relayed)).unwrap();
        assert_eq!(twice.server, "gate");
        assert_eq!(twice.target.as_deref(), Some("web"));
        assert_eq!(error_text(&twice.clone().into_error()), twice.message);
        assert_eq!(error_text("plain"), "plain");
    }

    /// Отказ во входе и негодный ключ сразу повторно не пробуются.
    #[test]
    fn a_rejected_login_is_not_tried_again() {
        let profile = failing_profile("web");
        let error = |step| ConnectionFailure::new(step, &profile, "x").into_error();
        assert!(!is_retryable_connection_error(&error(
            ConnectionStep::Authentication
        )));
        assert!(!is_retryable_connection_error(&error(
            ConnectionStep::PrivateKey
        )));
        assert!(is_retryable_connection_error(&error(
            ConnectionStep::Refused
        )));
        assert!(is_retryable_connection_error(&error(
            ConnectionStep::Handshake
        )));
        assert!(!is_retryable_connection_error(&error(
            ConnectionStep::NoSecret
        )));
        for step in [
            ConnectionStep::AgentUnavailable,
            ConnectionStep::AgentKeyMissing,
            ConnectionStep::AgentRefused,
            ConnectionStep::AgentSilent,
        ] {
            assert!(!is_retryable_connection_error(&error(step)), "{step:?}");
        }
        assert!(is_retryable_connection_error("Could not reach web: reset"));
    }

    /// Профиль с входом через этого агента.
    #[cfg(unix)]
    fn agent_draft(
        name: &str,
        port: u16,
        kind: &str,
        agent: &ssh_agent::tests::FakeAgent,
    ) -> crate::models::ServerDraft {
        let key = ssh_agent::AgentKey {
            blob: ssh_agent::tests::blob(kind),
            name: "work".to_string(),
        };
        crate::storage::tests::server(json!({
            "name": name, "host": "127.0.0.1", "port": port, "authMethod": "agent",
            "agentKey": ssh_agent::public_line(&key), "agentPath": agent.path(),
        }))
    }

    /// Без ключа у агента до сервера дело не доходит: он посчитал бы вход
    /// неудачным. Хранилище паролей для такого входа не нужно.
    #[cfg(unix)]
    #[test]
    fn a_missing_key_is_found_out_before_the_server_is_called() {
        use crate::storage::tests::{save, TempStore};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let agent = ssh_agent::tests::FakeAgent::with_key(&ssh_agent::tests::blob("ssh-rsa"), None);
        let temp = TempStore::new();
        let step = |error: &str| ConnectionFailure::parse(error).expect(error).step;

        let other = save(
            &temp.store,
            &agent_draft("web", port, "ssh-ed25519", &agent),
        );
        let error = SshClient::connect_with_cancellation(&other, None, &temp.store)
            .err()
            .unwrap();
        assert_eq!(step(&error), ConnectionStep::AgentKeyMissing);
        assert!(
            error.contains("SHA256:") && error.contains("work"),
            "{error}"
        );
        assert!(listener.accept().is_err());
        assert_eq!(
            step(&ensure_login_secrets(&other, &temp.store).unwrap_err()),
            ConnectionStep::AgentKeyMissing
        );

        let known = save(&temp.store, &agent_draft("ok", port, "ssh-rsa", &agent));
        assert_eq!(ensure_login_secrets(&known, &temp.store), Ok(()));
        // Проверяется каждый сервер пути, а не только конечный.
        let mut behind = agent_draft("behind", port, "ssh-rsa", &agent);
        behind.jump_host_id = Some(other.id);
        let behind = save(&temp.store, &behind);
        assert_eq!(
            step(&ensure_login_secrets(&behind, &temp.store).unwrap_err()),
            ConnectionStep::AgentKeyMissing
        );
        assert_eq!(agent.signatures_asked(), 0);
    }

    /// Каждый тип ключа, который файл считает проверяемым, библиотека
    /// действительно умеет запросить.
    #[test]
    fn every_checked_key_type_can_be_requested() {
        let supported = Session::new()
            .unwrap()
            .supported_algs(MethodType::HostKey)
            .unwrap();
        for key_type in crate::known_hosts::KEY_TYPES {
            let algorithm = if key_type == "ssh-rsa" {
                "rsa-sha2-512"
            } else {
                key_type
            };
            assert!(supported.contains(&algorithm), "{key_type}: {supported:?}");
        }
    }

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

    /// Вывод команды сохраняет байты, которые не являются UTF-8.
    #[test]
    fn output_keeps_bytes_that_are_not_utf8() {
        let mut buffer = Vec::new();
        let chunk = [b'#', 0xEF, 0xF0, 0xE8, 0xE2, b'\r', b'\n'];
        assert!(!append_output(&mut buffer, &chunk, Some(1024)));
        assert_eq!(buffer, chunk);
    }

    /// Вывод сверх предела помечается как обрезанный.
    #[test]
    fn output_over_the_limit_is_reported() {
        let mut buffer = Vec::new();
        assert!(!append_output(&mut buffer, b"abcd", Some(6)));
        assert!(append_output(&mut buffer, b"efgh", Some(6)));
        assert_eq!(buffer, b"abcdef");
        assert!(append_output(&mut buffer, b"i", Some(6)));
        assert!(!append_output(&mut buffer, b"", Some(6)));
    }

    /// Без предела вывод не обрезается.
    #[test]
    fn output_without_a_limit_is_never_truncated() {
        let mut buffer = Vec::new();
        assert!(!append_output(&mut buffer, &[0u8; 4096], None));
        assert_eq!(buffer.len(), 4096);
    }

    /// Имя службы не может нести с собой вторую команду.
    #[test]
    fn unit_names_cannot_carry_a_command() {
        for name in [
            "ssh.service",
            "getty@tty1.service",
            r"dev-disk-by\x2did.swap",
        ] {
            assert!(validate_unit_name(name).is_ok(), "{name}");
        }
        let long = format!("{}.service", "a".repeat(250));
        for name in [
            "",
            " ",
            "a b",
            "a;b",
            "a&b",
            "a|b",
            "a\nb",
            "-p.service",
            "--now",
            "a$(id).service",
            "a'b.service",
            "a/b.service",
            "служба.service",
            long.as_str(),
        ] {
            assert!(validate_unit_name(name).is_err(), "{name:?}");
        }
    }
}

/// Проверка ключей на настоящих серверах; запуск описан в
/// `remote_write::live_tests`. Файл ключей — временный, настоящий
/// `~/.ssh/known_hosts` тесты не открывают.
#[cfg(test)]
pub(crate) mod live_tests {
    use super::*;
    use crate::known_hosts::tests::{key, line};
    use crate::remote_write::live_tests::firewall_server_turn;

    /// Порт сервера, у которого есть ключи всех типов.
    const PLAIN: u16 = 2221;
    /// Порт сервера, у которого есть ещё и сертификат хоста.
    const WITH_CERTIFICATE: u16 = 2224;
    /// Порт сервера для входов, которые должны быть отклонены. OpenSSH
    /// штрафует адрес за каждый отклонённый вход (`PerSourcePenalties`,
    /// пять секунд) и с пятнадцати секунд штрафа перестаёт принимать от него
    /// соединения. Поэтому таких входов здесь не больше двух на весь прогон, и
    /// идут они не на тот сервер, с которым работает большинство тестов.
    const REJECTING: u16 = 2223;

    /// Хранилище с временным файлом ключей.
    pub(crate) struct Live {
        pub store: Store,
        dir: PathBuf,
        known_hosts: PathBuf,
    }

    /// Очередь к `sbx-debian-systemd`: тесты меняют на нём службы и пакеты.
    static SYSTEMD_SERVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Сервер с systemd, APT и журналом: хранилище, идентификатор профиля и
    /// очередь. Упавший тест очередь не ломает.
    pub(crate) fn systemd_server() -> (Live, String, std::sync::MutexGuard<'static, ()>) {
        let turn = SYSTEMD_SERVER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let live = Live::new();
        let server = live.trusted_server(2225);
        (live, server.id, turn)
    }

    /// Очередь к `sbx-docker`: тесты создают на нём контейнеры и удаляют их.
    static DOCKER_SERVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Сервер с настоящим Docker, чистый от прошлых тестов. `None` — сервера нет:
    /// он запускается отдельной командой, потому что требует `--privileged`.
    pub(crate) fn docker_server() -> Option<(Live, String, std::sync::MutexGuard<'static, ()>)> {
        if TcpStream::connect(("127.0.0.1", 2226)).is_err() {
            eprintln!(
                "SKIPPED: start sbx-docker with ./scripts/alpine-ssh-test-servers.sh up-docker"
            );
            return None;
        }
        let turn = DOCKER_SERVER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let live = Live::new();
        let server = live.trusted_server(2226);
        with_client(&live.store, &server.id, None, |client, _| {
            client.exec_ok(
                "docker ps -aq | xargs -r docker rm -f; docker volume ls -q | xargs -r docker volume rm; docker network prune -f; docker image ls --format '{{.Repository}}:{{.Tag}}' | grep -v '^alpine:3$' | xargs -r docker image rm; true",
            )
        })
        .unwrap();
        Some((live, server.id, turn))
    }

    /// Очередь к `sbx-debian-firewalld`: тесты запускают на нём firewalld и
    /// меняют его правила.
    static FIREWALLD_SERVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Сервер с firewalld. `None` — сервера нет: ему нужен Docker, который
    /// умеет запускать systemd в контейнере.
    pub(crate) fn firewalld_server() -> Option<(Live, String, std::sync::MutexGuard<'static, ()>)> {
        if TcpStream::connect(("127.0.0.1", 2227)).is_err() {
            eprintln!(
                "SKIPPED: start sbx-debian-firewalld with ./scripts/alpine-ssh-test-servers.sh up-firewalld"
            );
            return None;
        }
        let turn = FIREWALLD_SERVER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        forget_connections(2227);
        let live = Live::new();
        let server = live.trusted_server(2227);
        Some((live, server.id, turn))
    }

    /// Очередь к `sbx-debian-logind`: тесты назначают на нём перезагрузку и
    /// перезагружают его.
    static LOGIND_SERVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Сервер, который держит срок перезагрузки и возвращается после неё; план
    /// прошлых тестов снят. `None` — сервера нет: ему нужен Docker, который умеет
    /// запускать systemd в контейнере.
    pub(crate) fn logind_server() -> Option<(Live, String, std::sync::MutexGuard<'static, ()>)> {
        if TcpStream::connect(("127.0.0.1", 2228)).is_err() {
            eprintln!(
                "SKIPPED: start sbx-debian-logind with ./scripts/alpine-ssh-test-servers.sh up-logind"
            );
            return None;
        }
        let turn = LOGIND_SERVER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let live = Live::new();
        let server = live.trusted_server(2228);
        with_client(&live.store, &server.id, None, |client, _| {
            client.exec_ok("shutdown -c 2>&1; systemctl enable ssh.service 2>&1; rm -f /etc/ssh/sshd_config.d/zz-broken.conf")
        })
        .unwrap();
        Some((live, server.id, turn))
    }

    /// Ставит на сервер `program` перед настоящей (`real`) подставную: на словах
    /// `words` она отмечает начало и ждёт две секунды. Дождавшись отметки,
    /// отменяет операцию: отмена приходит точно посреди изменения. Подставную
    /// убирает сама, ещё до конца паузы: оболочка её уже прочла.
    pub(crate) fn cancel_in_the_middle(
        address: &str,
        program: &str,
        real: &str,
        words: &str,
        operation: &'static str,
    ) -> thread::JoinHandle<()> {
        let mut client = SshClient::connect_for_tests(address, "root", "servmgrbox123").unwrap();
        let text = format!(
            "#!/bin/sh\ncase \"$*\" in {words}) touch /tmp/sbx-middle; sleep 2 ;; esac\nexec {} \"$@\"",
            quote_shell(real)
        );
        let program = quote_shell(program);
        client
            .exec_ok(&format!(
                "rm -f /tmp/sbx-middle; printf '%s\\n' {} > {program} && chmod 755 {program}",
                quote_shell(&text)
            ))
            .unwrap();
        thread::spawn(move || {
            let seen = client.exec_ok(
                "for i in $(seq 1 300); do if [ -e /tmp/sbx-middle ]; then exit 0; fi; sleep 0.1; done; exit 1",
            );
            let _ = cancel_operation(operation);
            client
                .exec_ok(&format!("rm -f /tmp/sbx-middle {program}"))
                .unwrap();
            seen.expect("the change has never begun");
        })
    }

    /// Очищает таблицу соединений тестового сервера с файрволом. Тесты включают
    /// и выключают его сотни раз, и ядро копит записи о закрытых соединениях:
    /// одни пропускают новое соединение сквозь закрытый порт, другие вешают и
    /// разрешённое. Сервер, который не пускает, оставил упавший тест; дальше об
    /// этом скажет сам следующий.
    pub(crate) fn forget_connections(port: u16) {
        let address = format!("127.0.0.1:{port}");
        if let Ok(mut client) = SshClient::connect_for_tests(&address, "root", "servmgrbox123") {
            client.exec_ok("conntrack -F 2>/dev/null").expect(
                "conntrack is missing: start the test servers again with ./scripts/alpine-ssh-test-servers.sh up",
            );
        }
    }

    /// Хранилище с профилем `sbx-alpine-fw` и его идентификатор.
    pub(crate) fn fw_server() -> (Live, String) {
        let live = Live::new();
        let server = live.trusted_server(2224);
        (live, server.id)
    }

    /// Тот же `sbx-alpine-fw` по адресу контейнера `address`, но через
    /// промежуточный `sbx-debian-systemd`: для сервера это другой клиент, чем
    /// у остальных тестов, и общий счёт соединений им не мешает.
    pub(crate) fn fw_server_through_a_gate(address: &str) -> (Live, String) {
        const GATE: u16 = 2225;
        let live = Live::new();
        live.write(&[
            live.real_line(&format!("[127.0.0.1]:{GATE}"), GATE, "ssh-ed25519"),
            live.real_line(address, WITH_CERTIFICATE, "ssh-ed25519"),
        ]);
        let gate = live.server(GATE, None);
        let draft = crate::storage::tests::server(json!({
            "name": "behind the gate", "host": address, "username": "root", "port": 22,
            "password": "servmgrbox123", "jumpHostId": gate.id,
        }));
        let server = crate::storage::tests::save(&live.store, &draft);
        (live, server.id)
    }

    impl Live {
        /// Создаёт хранилище; файла ключей ещё нет.
        pub(crate) fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("servmgrbox-test-{}", uuid::Uuid::new_v4()));
            let known_hosts = dir.join("known_hosts");
            let store = Store::open(&dir.join("servmgrbox.db"), &dir.join("vault.bin"))
                .unwrap()
                .with_known_hosts(known_hosts.clone());
            store
                .unlock_credentials("master-password-for-tests")
                .unwrap();
            Self {
                store,
                dir,
                known_hosts,
            }
        }

        /// Сохраняет профиль root на этом порту.
        fn server(&self, port: u16, jump: Option<&str>) -> ServerProfile {
            let draft = crate::storage::tests::server(json!({
                "name": format!("port {port}"), "host": "127.0.0.1", "username": "root",
                "port": port, "password": "servmgrbox123", "jumpHostId": jump,
            }));
            crate::storage::tests::save(&self.store, &draft)
        }

        /// То же, но ключ сервера уже записан: подключение идёт без вопросов.
        pub(crate) fn trusted_server(&self, port: u16) -> ServerProfile {
            self.write(&[self.real_line(&format!("[127.0.0.1]:{port}"), port, "ssh-ed25519")]);
            self.server(port, None)
        }

        /// Профиль другого пользователя тестового сервера; ключ сервера уже
        /// записан.
        pub(crate) fn trusted_server_as(&self, port: u16, username: &str) -> ServerProfile {
            self.write(&[self.real_line(&format!("[127.0.0.1]:{port}"), port, "ssh-ed25519")]);
            let draft = crate::storage::tests::server(json!({
                "name": format!("{username} on port {port}"), "host": "127.0.0.1",
                "username": username, "port": port, "password": "servmgrbox123",
                "sudoPassword": "servmgrbox123",
            }));
            crate::storage::tests::save(&self.store, &draft)
        }

        /// Подключается со входом; возвращает текст ошибки.
        fn connect(&self, profile: &ServerProfile) -> Result<(), String> {
            SshClient::connect_with_cancellation(profile, None, &self.store).map(|_| ())
        }

        /// Записывает файл ключей.
        pub(crate) fn write(&self, lines: &[String]) {
            std::fs::write(&self.known_hosts, lines.join("\n")).unwrap();
        }

        /// Строка с настоящим ключом сервера этого типа. Ключ читается один раз
        /// за прогон: соединения без входа OpenSSH тоже штрафует, и десяток
        /// тестов сразу запирал бы сервер для остальных.
        pub(crate) fn real_line(&self, names: &str, port: u16, algorithm: &str) -> String {
            type Keys = std::collections::HashMap<(u16, String), Vec<u8>>;
            static KEYS: std::sync::LazyLock<std::sync::Mutex<Keys>> =
                std::sync::LazyLock::new(Default::default);
            let mut keys = KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let key = keys
                .entry((port, algorithm.to_string()))
                .or_insert_with(|| Self::read_host_key(port, algorithm));
            line(names, key)
        }

        /// Ключ сервера этого типа; вход не выполняется.
        fn read_host_key(port: u16, algorithm: &str) -> Vec<u8> {
            let stream = TcpStream::connect(("127.0.0.1", port))
                .expect("start the test servers: ./scripts/alpine-ssh-test-servers.sh up");
            let mut session = Session::new().unwrap();
            session.set_tcp_stream(stream);
            session.method_pref(MethodType::HostKey, algorithm).unwrap();
            session.handshake().unwrap();
            session.host_key().unwrap().0.to_vec()
        }
    }

    impl Drop for Live {
        /// Удаляет хранилище и файл ключей.
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Отпечаток из вопроса о новом или изменившемся ключе.
    fn asked(error: &str, marker: &str) -> serde_json::Value {
        serde_json::from_str(error.strip_prefix(marker).expect(error)).unwrap()
    }

    /// Порт, с которого пришло соединение: по нему соединения отличают друг от друга.
    fn source_port(client: &mut SshClient) -> Result<String, String> {
        let printed = client.exec_ok("echo \"$SSH_CONNECTION\"")?;
        Ok(printed
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_string())
    }

    /// У долгой работы своё соединение, и оба берутся из кэша повторно.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_long_work_has_a_connection_of_its_own() {
        let live = Live::new();
        let server = live.trusted_server(PLAIN);
        let screens = || {
            with_client(&live.store, &server.id, None, |client, _| {
                source_port(client)
            })
        };
        let long_work = || {
            with_long_work_client(&live.store, &server.id, None, |client, _| {
                source_port(client)
            })
        };

        let (first, second) = (screens().unwrap(), long_work().unwrap());
        assert!(!first.is_empty() && !second.is_empty());
        assert_ne!(first, second);
        assert_eq!(screens().unwrap(), first);
        assert_eq!(long_work().unwrap(), second);

        disconnect_server(&server.id).unwrap();
        assert_ne!(screens().unwrap(), first);
        assert_ne!(long_work().unwrap(), second);
        disconnect_server(&server.id).unwrap();
    }

    /// Пока идёт долгая команда, экран того же сервера получает ответ сразу.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_read_does_not_wait_for_long_work() {
        let live = Live::new();
        let server = live.trusted_server(PLAIN);
        std::thread::scope(|scope| {
            let long = scope.spawn(|| {
                with_long_work_client(&live.store, &server.id, None, |client, _| {
                    client.exec_ok("sleep 3; echo finished")
                })
            });
            std::thread::sleep(Duration::from_millis(500));
            let started = Instant::now();
            let read = with_client(&live.store, &server.id, None, |client, _| {
                client.exec_ok("echo read")
            });
            assert_eq!(read.unwrap().trim(), "read");
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "{:?}",
                started.elapsed()
            );
            assert_eq!(long.join().unwrap().unwrap().trim(), "finished");
        });
        disconnect_server(&server.id).unwrap();
    }

    /// Отключение сервера не обрывает команду, которая уже выполняется.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_running_command_survives_a_disconnect() {
        let live = Live::new();
        let server = live.trusted_server(PLAIN);
        std::thread::scope(|scope| {
            let running = scope.spawn(|| {
                with_client(&live.store, &server.id, None, |client, _| {
                    client.exec_ok("sleep 2; echo finished")
                })
            });
            std::thread::sleep(Duration::from_millis(700));
            disconnect_server(&server.id).unwrap();
            assert_eq!(running.join().unwrap().unwrap().trim(), "finished");
        });
        disconnect_server(&server.id).unwrap();
    }

    /// Любой записанный тип ключа подходит, а остальные случаи отвечают так же,
    /// как `ssh`.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_host_keys_are_judged_like_openssh_does() {
        let live = Live::new();
        let server = live.server(PLAIN, None);
        let own = format!("[127.0.0.1]:{PLAIN}");
        for algorithm in ["ssh-ed25519", "ecdsa-sha2-nistp256", "rsa-sha2-512"] {
            live.write(&[live.real_line(&own, PLAIN, algorithm)]);
            assert_eq!(live.connect(&server), Ok(()), "{algorithm}");
        }
        let ed25519 = live.real_line(&own, PLAIN, "ssh-ed25519");
        let other = |names: &str| line(names, &key("ssh-ed25519", 1));

        live.write(&["garbage".to_string(), ed25519.clone()]);
        assert_eq!(live.connect(&server), Ok(()));
        live.write(&[live.real_line("127.0.0.?,[127.*]:*", PLAIN, "ssh-ed25519")]);
        assert_eq!(live.connect(&server), Ok(()));

        live.write(&[ed25519.clone(), format!("@revoked {ed25519}")]);
        let error = live.connect(&server).unwrap_err();
        assert!(error.contains("marked as revoked"), "{error}");
        live.write(&[other("127.0.0.1")]);
        asked(&live.connect(&server).unwrap_err(), HOST_KEY_UNKNOWN);
        live.write(&[other(&own)]);
        asked(&live.connect(&server).unwrap_err(), HOST_KEY_MISMATCH);
    }

    /// Полный круг: вопрос, согласие, вход, смена ключа, предупреждение,
    /// замена, вход. Запись порта 22 остаётся.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_host_key_is_accepted_and_replaced() {
        let live = Live::new();
        let server = live.server(PLAIN, None);
        let question = asked(&live.connect(&server).unwrap_err(), HOST_KEY_UNKNOWN);
        let shown = question["fingerprint"].as_str().unwrap();
        assert!(accept_host_key(&live.store, &server.id, "127.0.0.1", PLAIN, "SHA256:x").is_err());
        assert!(!live.known_hosts.exists());
        accept_host_key(&live.store, &server.id, "127.0.0.1", PLAIN, shown).unwrap();
        assert_eq!(live.connect(&server), Ok(()));

        let old = key("ecdsa-sha2-nistp256", 1);
        let neighbour = line("127.0.0.1", &old);
        live.write(&[
            neighbour.clone(),
            line(&format!("[127.0.0.1]:{PLAIN}"), &old),
        ]);
        let question = asked(&live.connect(&server).unwrap_err(), HOST_KEY_MISMATCH);
        assert_eq!(
            question["oldFingerprints"],
            json!([format!("ecdsa-sha2-nistp256 {}", fingerprint(&old))])
        );
        let shown = question["newFingerprint"].as_str().unwrap();
        replace_host_key(&live.store, &server.id, "127.0.0.1", PLAIN, shown).unwrap();
        assert_eq!(live.connect(&server), Ok(()));
        let text = std::fs::read_to_string(&live.known_hosts).unwrap();
        assert!(text.starts_with(&format!("{neighbour}\n")), "{text}");
        assert_eq!(text.lines().count(), 2);
        // Обе записи находит и сам OpenSSH.
        for name in ["127.0.0.1".to_string(), format!("[127.0.0.1]:{PLAIN}")] {
            let found = std::process::Command::new("ssh-keygen")
                .args(["-F", &name, "-f"])
                .arg(&live.known_hosts)
                .output()
                .unwrap();
            assert!(found.status.success(), "{name}: {text}");
        }
    }

    /// Сертификат хоста не выдаётся за подмену, а о ключе промежуточного
    /// сервера спрашивают так же, как о ключе цели.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_certificate_and_a_bastion_raise_no_false_alarm() {
        let _turn = firewall_server_turn();
        let live = Live::new();
        let gate = live.server(WITH_CERTIFICATE, None);
        let own = format!("[127.0.0.1]:{WITH_CERTIFICATE}");
        live.write(&[live.real_line(&own, WITH_CERTIFICATE, "ssh-ed25519")]);
        assert_eq!(live.connect(&gate), Ok(()));

        // Устаревшая запись другого типа выше верной тревоги не вызывает.
        live.write(&[
            line(&own, &key("ssh-rsa", 1)),
            live.real_line(&own, WITH_CERTIFICATE, "ssh-ed25519"),
        ]);
        assert_eq!(live.connect(&gate), Ok(()));

        // За промежуточным сервером стоит он же, на своём порту 22.
        std::fs::remove_file(&live.known_hosts).unwrap();
        let target = live.server(22, Some(&gate.id));
        for port in [WITH_CERTIFICATE, 22] {
            let question = asked(&live.connect(&target).unwrap_err(), HOST_KEY_UNKNOWN);
            assert_eq!(question["port"], port);
            let shown = question["fingerprint"].as_str().unwrap();
            accept_host_key(&live.store, &target.id, "127.0.0.1", port, shown).unwrap();
        }
        assert_eq!(live.connect(&target), Ok(()));

        // У цели тот же адрес, что у промежуточного сервера. Вопрос о нём
        // первый, и согласие относится к нему, а не к цели.
        std::fs::remove_file(&live.known_hosts).unwrap();
        let twin = live.server(WITH_CERTIFICATE, Some(&gate.id));
        let question = asked(&live.connect(&twin).unwrap_err(), HOST_KEY_UNKNOWN);
        let shown = question["fingerprint"].as_str().unwrap();
        accept_host_key(&live.store, &twin.id, "127.0.0.1", WITH_CERTIFICATE, shown).unwrap();
        assert_eq!(live.connect(&gate), Ok(()));
    }

    /// Причина сбоя подключения к серверу из этого описания профиля.
    fn failure_of(live: &Live, draft: serde_json::Value) -> ConnectionFailure {
        let profile =
            crate::storage::tests::save(&live.store, &crate::storage::tests::server(draft));
        let error = live.connect(&profile).unwrap_err();
        ConnectionFailure::parse(&error).unwrap_or_else(|| panic!("no reason in: {error}"))
    }

    /// Настоящие сбои подключения получают свои шаги: закрытый порт, неверный
    /// пароль, негодный и отсутствующий файл ключа, неизвестное имя.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_failed_connection_names_its_step() {
        let live = Live::new();
        live.write(&[
            live.real_line(&format!("[127.0.0.1]:{PLAIN}"), PLAIN, "ssh-ed25519"),
            live.real_line(
                &format!("[127.0.0.1]:{REJECTING}"),
                REJECTING,
                "ssh-ed25519",
            ),
        ]);

        // Порт только что был занят этим тестом и освобождён: его никто не слушает.
        let closed = TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let refused = failure_of(
            &live,
            json!({ "name": "closed", "host": "127.0.0.1", "username": "root", "port": closed, "password": "x" }),
        );
        assert_eq!(refused.step, ConnectionStep::Refused);
        assert_eq!(
            (refused.server.as_str(), refused.host.as_str(), refused.port),
            ("closed", "127.0.0.1", closed)
        );
        assert!(!refused.detail.is_empty() && refused.target.is_none());

        // Через `with_client`, как из команды: причина доходит целиком, а
        // отклонённый вход не пробуется второй раз.
        let wrong = crate::storage::tests::save(
            &live.store,
            &crate::storage::tests::server(json!({
                "name": "wrong password", "host": "127.0.0.1", "username": "root",
                "port": REJECTING, "password": "not-the-password",
            })),
        );
        let error = with_client(&live.store, &wrong.id, None, |_, _| Ok(())).unwrap_err();
        let rejected = ConnectionFailure::parse(&error).expect(&error);
        assert_eq!(rejected.step, ConnectionStep::Authentication);
        assert_eq!(rejected.server, "wrong password");
        assert!(!rejected.detail.is_empty());

        let garbage = live.dir.join("garbage-key");
        std::fs::write(&garbage, "this is not a private key\n").unwrap();
        let unreadable = failure_of(
            &live,
            json!({ "name": "bad key", "host": "127.0.0.1", "username": "root", "port": PLAIN, "authMethod": "privateKey", "keyPath": garbage }),
        );
        assert_eq!(
            unreadable.step,
            ConnectionStep::PrivateKey,
            "{unreadable:?}"
        );

        let missing = live.dir.join("no-such-key");
        let absent = failure_of(
            &live,
            json!({ "name": "no key", "host": "127.0.0.1", "username": "root", "port": PLAIN, "authMethod": "privateKey", "keyPath": missing }),
        );
        assert_eq!(absent.step, ConnectionStep::PrivateKey);
        assert!(
            absent.detail.starts_with(&missing.display().to_string()),
            "{}",
            absent.detail
        );

        // Имя в зоне `.invalid` не находится никогда (RFC 2606).
        let unknown = failure_of(
            &live,
            json!({ "name": "nowhere", "host": "servmgrbox-test.invalid", "username": "root", "port": 22, "password": "x" }),
        );
        assert_eq!(unknown.step, ConnectionStep::Resolve);
    }

    /// OpenSSH, который после отклонённых входов закрывает соединения сразу,
    /// объяснён этими входами, а не только несостоявшимся рукопожатием. Свой
    /// `sshd` со штрафом стоит за промежуточным сервером: остальных тестов штраф
    /// не касается.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_pause_after_rejected_logins_is_explained() {
        const STRICT: u16 = 2299;
        let _turn = firewall_server_turn();
        let mut root =
            SshClient::connect_for_tests("127.0.0.1:2224", "root", "servmgrbox123").unwrap();
        root.exec_ok("/usr/sbin/sshd -p 2299 -o ListenAddress=127.0.0.1 -o PidFile=/run/sbx-strict.pid -o 'PerSourcePenalties=authfail:60s min:1s'")
            .unwrap();
        let live = Live::new();
        live.write(&[
            live.real_line(
                &format!("[127.0.0.1]:{WITH_CERTIFICATE}"),
                WITH_CERTIFICATE,
                "ssh-ed25519",
            ),
            live.real_line(
                &format!("[127.0.0.1]:{STRICT}"),
                WITH_CERTIFICATE,
                "ssh-ed25519",
            ),
        ]);
        let gate = live.server(WITH_CERTIFICATE, None);
        let good = live.server(STRICT, Some(&gate.id));
        let before = live.connect(&good);
        let wrong = json!({
            "name": "wrong", "host": "127.0.0.1", "username": "root", "port": STRICT,
            "password": "not-the-password", "jumpHostId": gate.id,
        });
        let first = failure_of(&live, wrong);
        let paused = live.connect(&good);
        root.exec_ok("kill $(cat /run/sbx-strict.pid)").unwrap();
        assert_eq!(before, Ok(()));
        assert_eq!(first.step, ConnectionStep::Authentication);
        let failure = ConnectionFailure::parse(&paused.unwrap_err()).unwrap();
        assert_eq!(failure.step, ConnectionStep::Penalized, "{failure:?}");
    }

    /// Способ, которого сервер не принимает, назван без попытки войти, а
    /// отклонённый ключ сервер засчитывает один раз: вопрос о способах неудачей
    /// не считается. Свои `sshd` стоят за промежуточным сервером; о неудачах
    /// не с паролем они пишут только на уровне `VERBOSE`.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_rejected_login_says_what_the_server_accepts() {
        use LoginKind::{KeyboardInteractive, Password, PublicKey};
        const KEYS_ONLY: u16 = 2311;
        const PASSWORDS_ONLY: u16 = 2312;
        const BOTH: u16 = 2313;
        let _turn = firewall_server_turn();
        let mut root =
            SshClient::connect_for_tests("127.0.0.1:2224", "root", "servmgrbox123").unwrap();
        for (port, options) in [
            (
                KEYS_ONLY,
                "-o PasswordAuthentication=no -o KbdInteractiveAuthentication=no",
            ),
            (
                PASSWORDS_ONLY,
                "-o PubkeyAuthentication=no -o KbdInteractiveAuthentication=no",
            ),
            (BOTH, ""),
        ] {
            root.exec_ok(&format!(
                "rm -f /tmp/sbx-{port}.log; /usr/sbin/sshd -p {port} -E /tmp/sbx-{port}.log -o ListenAddress=127.0.0.1 -o PidFile=/run/sbx-{port}.pid -o PerSourcePenalties=no -o LogLevel=VERBOSE {options}"
            ))
            .unwrap();
        }
        let live = Live::new();
        live.write(
            &[WITH_CERTIFICATE, KEYS_ONLY, PASSWORDS_ONLY, BOTH].map(|port| {
                live.real_line(
                    &format!("[127.0.0.1]:{port}"),
                    WITH_CERTIFICATE,
                    "ssh-ed25519",
                )
            }),
        );
        let key = live.dir.join("stranger");
        let made = std::process::Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key)
            .status()
            .unwrap();
        assert!(made.success());
        let gate = live.server(WITH_CERTIFICATE, None);
        let attempt = |port: u16, with_key: bool| {
            let mut draft = json!({
                "name": format!("behind {port}"), "host": "127.0.0.1", "username": "root",
                "port": port, "password": "not-the-password", "jumpHostId": gate.id,
            });
            if with_key {
                draft["authMethod"] = json!("privateKey");
                draft["keyPath"] = json!(key);
            }
            let failure = failure_of(&live, draft);
            assert_eq!(failure.step, ConnectionStep::Authentication);
            *failure.login.unwrap()
        };
        let password_refused = attempt(KEYS_ONLY, false);
        let key_refused = attempt(PASSWORDS_ONLY, true);
        // Память об отказах различает серверы по тому, через кого к ним идут.
        let remembered = |port| {
            live.store.list_servers().unwrap().iter().any(|server| {
                server.port == port
                    && server.jump_host_id.is_some()
                    && was_rejected_recently(route_of(server))
            })
        };
        assert!(!remembered(KEYS_ONLY) && !remembered(PASSWORDS_ONLY));
        let key_rejected = attempt(BOTH, true);
        let password_rejected = attempt(BOTH, false);
        assert!(remembered(BOTH));
        let mut failures = |port: u16| {
            root.exec_ok(&format!(
                "sleep 0.3; kill $(cat /run/sbx-{port}.pid); grep -c '^Failed ' /tmp/sbx-{port}.log || true"
            ))
            .unwrap()
            .trim()
            .to_string()
        };
        let counted = [KEYS_ONLY, PASSWORDS_ONLY, BOTH].map(&mut failures);

        assert_eq!(password_refused.offers, Some(vec![PublicKey]));
        assert_eq!(password_refused.key, None);
        assert_eq!(key_refused.offers, Some(vec![Password]));
        assert_eq!(key_refused.key, Some(key.display().to_string()));
        assert_eq!(key_rejected.method, AuthMethod::PrivateKey);
        assert_eq!(key_rejected.username, "root");
        assert_eq!(
            key_rejected.offers,
            Some(vec![PublicKey, Password, KeyboardInteractive])
        );
        assert!(!password_rejected.second_factor);
        assert_eq!(counted[..2], ["0", "0"], "nothing was tried in vain");
        // По одной на ключ и на пароль. О входе вопросами, который идёт вслед за
        // паролем, этот `sshd` строки не пишет.
        assert_eq!(counted[2], "2");
    }

    /// Чем заканчивается соединение посреди входа.
    #[derive(Clone, Copy, PartialEq)]
    enum Loss {
        /// Сервер замолчал, соединение не закрыто.
        Silence,
        /// Соединение закрыто.
        Closed,
    }

    /// Начинает вход на `PLAIN`, когда рукопожатие уже прошло, а соединение
    /// пропало, и возвращает названный шаг. С `asks_first` связь пропадает уже на
    /// вопросе о способах входа. Настоящий сервер стоит за
    /// посредником: иначе сеть не оборвать в нужный миг.
    fn step_of_a_lost_login(
        live: &Live,
        profile: &ServerProfile,
        loss: Loss,
        asks_first: bool,
    ) -> ConnectionStep {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let near = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (relay, _) = listener.accept().unwrap();
        let server = TcpStream::connect(("127.0.0.1", PLAIN)).unwrap();
        let lost = Arc::new(AtomicBool::new(false));
        let threads = [(&relay, &server), (&server, &relay)].map(|(from, to)| {
            let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
            let lost = lost.clone();
            thread::spawn(move || {
                let mut buffer = [0u8; 4096];
                while let Ok(size @ 1..) = from.read(&mut buffer) {
                    if !lost.load(Ordering::SeqCst) && to.write_all(&buffer[..size]).is_err() {
                        break;
                    }
                }
            })
        });
        let mut session = Session::new().unwrap();
        session.set_tcp_stream(near);
        session.handshake().unwrap();
        session.set_timeout(700);
        lost.store(true, Ordering::SeqCst);
        if loss == Loss::Closed {
            relay.shutdown(std::net::Shutdown::Both).unwrap();
        }
        let error = if asks_first {
            ask_login_kinds(&session, profile).map(|_| ())
        } else {
            authenticate(&session, profile, &live.store, None)
        }
        .unwrap_err();
        let _ = relay.shutdown(std::net::Shutdown::Both);
        let _ = server.shutdown(std::net::Shutdown::Both);
        for thread in threads {
            thread.join().unwrap();
        }
        ConnectionFailure::parse(&error).expect(&error).step
    }

    /// Связь, пропавшая во время входа, — не отказ сервера: пароль и ключ
    /// остаются верными, и пользователь не должен идти их менять.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_connection_lost_during_the_login_is_not_a_rejection() {
        let live = Live::new();
        let profile = live.server(PLAIN, None);
        for asks_first in [true, false] {
            for (loss, step) in [
                (Loss::Silence, ConnectionStep::Timeout),
                (Loss::Closed, ConnectionStep::Handshake),
            ] {
                assert_eq!(
                    step_of_a_lost_login(&live, &profile, loss, asks_first),
                    step
                );
            }
        }
    }

    /// Отказ во входе на промежуточный сервер называет его, а не конечный.
    #[test]
    #[ignore = "needs the SSH test servers"]
    fn live_a_failure_on_a_bastion_names_the_bastion() {
        let live = Live::new();
        live.write(&[live.real_line(
            &format!("[127.0.0.1]:{REJECTING}"),
            REJECTING,
            "ssh-ed25519",
        )]);
        let gate = crate::storage::tests::save(
            &live.store,
            &crate::storage::tests::server(json!({
                "name": "gate", "host": "127.0.0.1", "username": "root", "port": REJECTING,
                "password": "not-the-password",
            })),
        );
        let failure = failure_of(
            &live,
            json!({ "name": "behind", "host": "127.0.0.1", "username": "root", "port": 22, "password": "servmgrbox123", "jumpHostId": gate.id }),
        );
        assert_eq!(failure.step, ConnectionStep::Authentication);
        assert_eq!(
            (
                failure.server.as_str(),
                failure.port,
                failure.target.as_deref()
            ),
            ("gate", REJECTING, Some("behind"))
        );
    }
}
