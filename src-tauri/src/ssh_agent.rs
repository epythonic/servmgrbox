//! Разговор с ssh-agent этого компьютера: какие ключи у него есть и подпись
//! одним из них. Закрытых ключей агент не отдаёт, и приложение их не просит.
//!
//! Готовый клиент libssh2 не подошёл: молчащего агента он ждёт без срока, а его
//! отказ неотличим от отказа сервера. Агент бывает и чужой программой, поэтому
//! ни длинам, ни числам в его ответе веры нет.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::{Error, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use crate::known_hosts::{fingerprint, key_algorithm};
use serde::Serialize;

/// Что ответил агент на вопрос о ключах.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentState {
    Listed,
    /// Система адреса агента не назвала.
    NoAddress,
    /// По адресу никто не отвечает или отвечает не агент.
    Unavailable,
    /// Агент молчал до конца срока.
    Silent,
}

/// Ключ агента для выбора в форме.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentKeyChoice {
    /// Открытый ключ строкой: она и сохраняется в сервере.
    pub public_key: String,
    pub name: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub usage: KeyUse,
}

/// Ключи агента или причина, по которой их не видно.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentKeys {
    pub state: AgentState,
    /// К кому обращались; `None`, если адреса нет.
    pub address: Option<String>,
    /// Слова системы; пусто, если их нет.
    pub detail: String,
    pub keys: Vec<AgentKeyChoice>,
    /// Ключ, о котором спросила форма: её сохранённого у агента может и не быть.
    pub known: Option<AgentKeyChoice>,
}

/// Сколько ждать список ключей: обычно агент отвечает сразу.
pub(crate) const LIST_WAIT: Duration = Duration::from_secs(10);
/// Сколько ждать подпись. Человеку нужно время прикоснуться к брелоку, а sshd
/// по умолчанию закрывает незаконченный вход через две минуты.
pub(crate) const SIGN_WAIT: Duration = Duration::from_secs(60);
/// Сколько ждать подпись при проверке изменения. Два таких входа вместе с
/// остальной проверкой укладываются в срок отката файрвола.
pub(crate) const CHECK_WAIT: Duration = Duration::from_secs(25);
/// Как часто проверяется, не отменено ли ожидание.
const STEP: Duration = Duration::from_millis(200);
/// Ответ длиннее этого не читается: столько же допускает OpenSSH.
const ANSWER_LIMIT: usize = 256 * 1024;
/// Длиннее этого имя ключа не показывается.
const NAME_LIMIT: usize = 200;

/// Номера сообщений протокола агента (draft-miller-ssh-agent).
const FAILURE: u8 = 5;
const REQUEST_IDENTITIES: u8 = 11;
const IDENTITIES_ANSWER: u8 = 12;
const SIGN_REQUEST: u8 = 13;
const SIGN_RESPONSE: u8 = 14;

/// Почему агент не помог.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AgentFailure {
    /// Адреса агента нет: система его не назвала, и в сервере он не указан.
    NoAddress,
    /// По адресу никто не отвечает или ответ не похож на ответ агента.
    Unavailable(String),
    /// Ключа, которым надо войти, у агента нет. Запертый агент отвечает так же.
    KeyMissing,
    /// Агент не подписал: отказался сам или запрос отклонил пользователь.
    Refused(String),
    /// Ответа не было до конца срока.
    Silent(Duration),
    /// Ожидание прервал пользователь.
    Cancelled,
}

/// Ключ, который есть у агента.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentKey {
    /// Открытая половина, как её пишут в `authorized_keys` в base64.
    pub blob: Vec<u8>,
    /// Имя, которое ключу дал агент; только для показа.
    pub name: String,
}

/// Подпись агента: каким алгоритмом сделана и сами данные без его названия.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Signature {
    pub algorithm: Vec<u8>,
    /// Подпись, а у ключей FIDO за ней флаги и счётчик.
    pub rest: Vec<u8>,
}

/// Сколько ждать и по чьему слову перестать.
#[derive(Clone, Copy)]
pub(crate) struct Wait<'a> {
    pub limit: Duration,
    pub cancellation: Option<&'a Arc<AtomicBool>>,
}

impl Wait<'_> {
    /// Ожидание, которое никто не отменит.
    pub(crate) fn for_at_most(limit: Duration) -> Self {
        Self {
            limit,
            cancellation: None,
        }
    }
}

/// Агент по его адресу. Соединение открывается на каждую просьбу.
#[derive(Debug, Clone)]
pub(crate) struct Agent {
    address: PathBuf,
}

impl Agent {
    /// Агент по адресу из сервера, а без него — тот же, что у команды `ssh`.
    pub(crate) fn at(path: Option<&str>) -> Result<Self, AgentFailure> {
        path.map(crate::ssh::expand_path)
            .or_else(system_address)
            .map(|address| Self { address })
            .ok_or(AgentFailure::NoAddress)
    }

    /// Где этот агент; для показа.
    pub(crate) fn address(&self) -> String {
        self.address.to_string_lossy().into_owned()
    }

    /// Какие ключи у агента есть. Подтверждения для этого не нужно.
    pub(crate) fn keys(&self, wait: Wait<'_>) -> Result<Vec<AgentKey>, AgentFailure> {
        let answer = self.ask(vec![REQUEST_IDENTITIES], wait)?;
        read_keys(&answer).ok_or_else(|| self.unavailable("the answer is not a list of keys"))
    }

    /// Есть ли у агента этот ключ: ошибка, если нет.
    pub(crate) fn ensure_key(&self, blob: &[u8], wait: Wait<'_>) -> Result<(), AgentFailure> {
        self.keys(wait)?
            .iter()
            .any(|key| key.blob == blob)
            .then_some(())
            .ok_or(AgentFailure::KeyMissing)
    }

    /// Просит подписать `data` этим ключом. Агент может спросить согласия у
    /// пользователя, поэтому ответ приходит не сразу.
    pub(crate) fn sign(
        &self,
        blob: &[u8],
        data: &[u8],
        flags: u32,
        wait: Wait<'_>,
    ) -> Result<Signature, AgentFailure> {
        let mut request = vec![SIGN_REQUEST];
        put(&mut request, blob);
        put(&mut request, data);
        request.extend_from_slice(&flags.to_be_bytes());
        let answer = self.ask(request, wait)?;
        if answer.first() == Some(&FAILURE) {
            return Err(AgentFailure::Refused(String::new()));
        }
        read_signature(&answer).ok_or_else(|| {
            AgentFailure::Refused("the answer of the agent is not a signature".to_string())
        })
    }

    /// Причина с адресом: без него непонятно, о каком агенте речь.
    fn unavailable(&self, detail: impl std::fmt::Display) -> AgentFailure {
        AgentFailure::Unavailable(format!("{}: {detail}", self.address()))
    }

    /// Один вопрос и один ответ. Обмен идёт в отдельном потоке: у именованного
    /// канала Windows срока чтения нет, и ждать на нём самом было бы нельзя.
    /// Брошенный поток закрывает соединение и заканчивается сам.
    fn ask(&self, request: Vec<u8>, wait: Wait<'_>) -> Result<Vec<u8>, AgentFailure> {
        let abandoned = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel();
        let address = self.address.clone();
        let stop = abandoned.clone();
        thread::spawn(move || {
            // Получателя нет, если ответа уже не ждут.
            let _ = sender.send(exchange(&address, &request, &stop));
        });
        let started = Instant::now();
        let failure = loop {
            let left = wait.limit.saturating_sub(started.elapsed());
            match receiver.recv_timeout(left.min(STEP)) {
                Ok(answer) => return answer.map_err(|error| self.unavailable(error)),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break self.unavailable("the exchange stopped")
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if wait
                .cancellation
                .is_some_and(|flag| flag.load(Ordering::Relaxed))
            {
                break AgentFailure::Cancelled;
            }
            if started.elapsed() >= wait.limit {
                break AgentFailure::Silent(wait.limit);
            }
        };
        abandoned.store(true, Ordering::Relaxed);
        Err(failure)
    }
}

/// Адрес агента, к которому обратилась бы команда `ssh`.
fn system_address() -> Option<PathBuf> {
    let named = std::env::var_os("SSH_AUTH_SOCK").filter(|value| !value.is_empty());
    match named {
        Some(address) => Some(address.into()),
        None if cfg!(windows) => Some(PathBuf::from(r"\\.\pipe\openssh-ssh-agent")),
        None => None,
    }
}

/// Соединяется с агентом. Чтение возвращается каждые [`STEP`], чтобы заметить,
/// что ответа больше не ждут.
#[cfg(unix)]
fn open(address: &Path) -> std::io::Result<impl Read + Write> {
    let stream = std::os::unix::net::UnixStream::connect(address)?;
    stream.set_read_timeout(Some(STEP))?;
    stream.set_write_timeout(Some(LIST_WAIT))?;
    Ok(stream)
}

/// Соединяется с агентом: канал Windows открывается как файл. Занятый канал
/// освобождается быстро, поэтому попытка повторяется.
#[cfg(windows)]
fn open(address: &Path) -> std::io::Result<impl Read + Write> {
    /// `ERROR_PIPE_BUSY`.
    const BUSY: i32 = 231;
    let started = Instant::now();
    loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(address)
        {
            Err(error) if error.raw_os_error() == Some(BUSY) && started.elapsed() < LIST_WAIT => {
                thread::sleep(STEP);
            }
            other => return other,
        }
    }
}

/// Отправляет просьбу и читает ответ целиком.
fn exchange(address: &Path, request: &[u8], stop: &AtomicBool) -> std::io::Result<Vec<u8>> {
    let mut stream = open(address)?;
    let mut message = Vec::with_capacity(request.len() + 4);
    put(&mut message, request);
    stream.write_all(&message)?;
    let mut length = [0; 4];
    fill(&mut stream, &mut length, stop)?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > ANSWER_LIMIT {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "the length of the answer is impossible",
        ));
    }
    let mut answer = vec![0; length];
    fill(&mut stream, &mut answer, stop)?;
    Ok(answer)
}

/// Заполняет буфер, пока ответа ждут.
fn fill(stream: &mut impl Read, mut buffer: &mut [u8], stop: &AtomicBool) -> std::io::Result<()> {
    while !buffer.is_empty() {
        if stop.load(Ordering::Relaxed) {
            return Err(ErrorKind::TimedOut.into());
        }
        match stream.read(buffer) {
            Ok(0) => {
                return Err(Error::new(
                    ErrorKind::UnexpectedEof,
                    "the agent closed the connection",
                ))
            }
            Ok(count) => buffer = &mut buffer[count..],
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Дописывает часть сообщения с её длиной.
pub(crate) fn put(message: &mut Vec<u8>, part: &[u8]) {
    // Части короче предела ответа агента или пакета SSH, поэтому длина влезает.
    let length = u32::try_from(part.len()).unwrap_or(u32::MAX);
    message.extend_from_slice(&length.to_be_bytes());
    message.extend_from_slice(part);
}

/// Отделяет от сообщения первую часть; `None`, если она короче обещанного.
pub(crate) fn take<'a>(message: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (length, rest) = message.split_first_chunk::<4>()?;
    let length = u32::from_be_bytes(*length) as usize;
    let part = rest.get(..length)?;
    *message = &rest[length..];
    Some(part)
}

/// Ключи из ответа агента; `None`, если это не список. Объявленному числу
/// ключей верят, только если они в ответе есть.
fn read_keys(answer: &[u8]) -> Option<Vec<AgentKey>> {
    let rest = answer.strip_prefix(&[IDENTITIES_ANSWER])?;
    let (count, mut rest) = rest.split_first_chunk::<4>()?;
    let mut keys = Vec::new();
    for _ in 0..u32::from_be_bytes(*count) {
        let blob = take(&mut rest)?.to_vec();
        let name = shown_name(take(&mut rest)?);
        keys.push(AgentKey { blob, name });
    }
    Some(keys)
}

/// Имя ключа для показа: одна строка без управляющих знаков.
fn shown_name(name: &[u8]) -> String {
    String::from_utf8_lossy(name)
        .chars()
        .filter(|letter| !letter.is_control())
        .take(NAME_LIMIT)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Подпись из ответа агента; `None`, если это не подпись.
fn read_signature(answer: &[u8]) -> Option<Signature> {
    let mut rest = answer.strip_prefix(&[SIGN_RESPONSE])?;
    let mut signature = take(&mut rest)?;
    let algorithm = take(&mut signature)?.to_vec();
    (!signature.is_empty()).then(|| Signature {
        algorithm,
        rest: signature.to_vec(),
    })
}

/// Годится ли ключ этого вида для входа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyUse {
    Usable,
    /// Сертификат: им приложение входить не умеет.
    Certificate,
    /// Вид ключа, которого приложение не знает.
    Unsupported,
}

/// Можно ли войти ключом с такими данными.
pub(crate) fn key_use(blob: &[u8]) -> KeyUse {
    match key_algorithm(blob) {
        Some(
            "ssh-ed25519"
            | "ssh-rsa"
            | "ecdsa-sha2-nistp256"
            | "ecdsa-sha2-nistp384"
            | "ecdsa-sha2-nistp521"
            | "sk-ssh-ed25519@openssh.com"
            | "sk-ecdsa-sha2-nistp256@openssh.com",
        ) => KeyUse::Usable,
        Some(name) if name.contains("-cert-v0") => KeyUse::Certificate,
        _ => KeyUse::Unsupported,
    }
}

/// Открытый ключ строкой: вид, данные, имя. Так он хранится в сервере.
pub(crate) fn public_line(key: &AgentKey) -> String {
    let algorithm = key_algorithm(&key.blob).unwrap_or_default();
    format!("{algorithm} {} {}", STANDARD.encode(&key.blob), key.name)
        .trim_end()
        .to_string()
}

/// Данные ключа из такой строки; `None`, если это не ключ, которым можно войти.
pub(crate) fn blob_of(line: &str) -> Option<Vec<u8>> {
    let mut words = line.split_whitespace();
    let (kind, data) = (words.next()?, words.next()?);
    let blob = STANDARD.decode(data).ok()?;
    (key_algorithm(&blob) == Some(kind) && key_use(&blob) == KeyUse::Usable).then_some(blob)
}

/// Имя ключа из строки сервера: всё после вида и данных.
fn name_of(line: &str) -> &str {
    line.splitn(3, ' ').nth(2).unwrap_or_default()
}

/// Отпечаток и имя ключа из строки сервера: по ним его узнаёт человек.
pub(crate) fn describe(line: &str) -> String {
    let print = blob_of(line).map(|blob| fingerprint(&blob));
    format!("{} {}", print.unwrap_or_default(), name_of(line))
        .trim()
        .to_string()
}

/// Ключи агента для формы сервера. Подписи не просит, поэтому подтверждать
/// ничего не нужно. `known` — ключ, уже выбранный в форме: его отпечаток нужен,
/// даже если у агента такого ключа нет.
pub(crate) fn list(path: Option<&str>, known: Option<&str>) -> AgentKeys {
    let agent = Agent::at(path);
    let address = agent.as_ref().ok().map(Agent::address);
    let found = agent.and_then(|agent| agent.keys(Wait::for_at_most(LIST_WAIT)));
    let (state, detail, keys) = match found {
        Ok(keys) => (AgentState::Listed, String::new(), keys),
        Err(AgentFailure::NoAddress) => (AgentState::NoAddress, String::new(), Vec::new()),
        Err(AgentFailure::Silent(_)) => (AgentState::Silent, String::new(), Vec::new()),
        Err(AgentFailure::Unavailable(detail) | AgentFailure::Refused(detail)) => {
            (AgentState::Unavailable, detail, Vec::new())
        }
        Err(AgentFailure::KeyMissing | AgentFailure::Cancelled) => {
            (AgentState::Unavailable, String::new(), Vec::new())
        }
    };
    let choice = |key: AgentKey| AgentKeyChoice {
        public_key: public_line(&key),
        algorithm: key_algorithm(&key.blob).unwrap_or_default().to_string(),
        fingerprint: fingerprint(&key.blob),
        usage: key_use(&key.blob),
        name: key.name,
    };
    AgentKeys {
        state,
        address,
        detail,
        keys: keys.into_iter().map(choice).collect(),
        known: known.and_then(|line| {
            let name = name_of(line).to_string();
            blob_of(line).map(|blob| choice(AgentKey { blob, name }))
        }),
    }
}

/// Поддельный агент для тестов: настоящий агент пользователя они не трогают.
#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// Агент, который на каждое сообщение отвечает заданной функцией. `None` —
    /// промолчать, оставив соединение открытым.
    pub(crate) struct FakeAgent {
        folder: PathBuf,
        asked: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl FakeAgent {
        /// Запускает агента с этими ответами.
        pub(crate) fn new(
            answer: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync + 'static,
        ) -> Self {
            // Путь сокета ограничен сотней знаков, поэтому имя короткое.
            let name = uuid::Uuid::new_v4().simple().to_string();
            let folder = std::env::temp_dir().join(format!("sbx-{}", &name[..12]));
            std::fs::create_dir(&folder).unwrap();
            let listener = UnixListener::bind(folder.join("agent")).unwrap();
            let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let (counter, answer) = (asked.clone(), Arc::new(answer));
            thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (counter, answer) = (counter.clone(), answer.clone());
                    thread::spawn(move || serve(stream, &counter, &*answer));
                }
            });
            Self { folder, asked }
        }

        /// Агент с одним ключом, который на просьбу подписать отвечает `reply`.
        pub(crate) fn with_key(blob: &[u8], reply: Option<Vec<u8>>) -> Self {
            let list = list_answer(&[(blob, "fake key")]);
            Self::new(move |request| match request.first() {
                Some(&REQUEST_IDENTITIES) => Some(list.clone()),
                _ => reply.clone(),
            })
        }

        /// Адрес для поля сервера.
        pub(crate) fn path(&self) -> String {
            self.folder.join("agent").to_string_lossy().into_owned()
        }

        /// Сколько просьб о подписи получил агент.
        pub(crate) fn signatures_asked(&self) -> usize {
            self.asked.load(Ordering::Relaxed)
        }
    }

    impl Drop for FakeAgent {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// Отвечает на сообщения одного соединения, пока его не закроют.
    fn serve(
        mut stream: std::os::unix::net::UnixStream,
        asked: &std::sync::atomic::AtomicUsize,
        answer: &dyn Fn(&[u8]) -> Option<Vec<u8>>,
    ) {
        loop {
            let mut length = [0; 4];
            if stream.read_exact(&mut length).is_err() {
                return;
            }
            let mut request = vec![0; u32::from_be_bytes(length) as usize];
            stream.read_exact(&mut request).unwrap();
            if request.first() == Some(&SIGN_REQUEST) {
                asked.fetch_add(1, Ordering::Relaxed);
            }
            if let Some(reply) = answer(&request) {
                let mut message = Vec::new();
                put(&mut message, &reply);
                let _ = stream.write_all(&message);
            }
        }
    }

    /// Ответ со списком ключей.
    pub(crate) fn list_answer(keys: &[(&[u8], &str)]) -> Vec<u8> {
        let mut answer = vec![IDENTITIES_ANSWER];
        answer.extend_from_slice(&u32::try_from(keys.len()).unwrap().to_be_bytes());
        for (blob, name) in keys {
            put(&mut answer, blob);
            put(&mut answer, name.as_bytes());
        }
        answer
    }

    /// Ответ с подписью: алгоритм и то, что идёт за ним.
    pub(crate) fn signature_answer(algorithm: &str, rest: &[u8]) -> Vec<u8> {
        let mut signature = Vec::new();
        put(&mut signature, algorithm.as_bytes());
        signature.extend_from_slice(rest);
        let mut answer = vec![SIGN_RESPONSE];
        put(&mut answer, &signature);
        answer
    }

    /// Данные ключа этого вида; за видом стоит выдуманная середина.
    pub(crate) fn blob(kind: &str) -> Vec<u8> {
        let mut blob = Vec::new();
        put(&mut blob, kind.as_bytes());
        put(&mut blob, &[7; 32]);
        blob
    }

    /// Недолгое ожидание для тестов.
    fn shortly() -> Wait<'static> {
        Wait::for_at_most(Duration::from_millis(500))
    }

    /// Ключи, которые видны у агента с таким ответом на любую просьбу.
    fn keys_of(reply: Vec<u8>) -> Result<Vec<AgentKey>, AgentFailure> {
        let fake = FakeAgent::new(move |_| Some(reply.clone()));
        Agent::at(Some(&fake.path())).unwrap().keys(shortly())
    }

    #[test]
    fn keys_are_read_with_their_names() {
        let (one, two) = (blob("ssh-ed25519"), blob("ssh-rsa"));
        let keys = keys_of(list_answer(&[(&one, "work"), (&two, "a\u{1b}[31m\nb ")])).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!((&keys[0].blob, keys[0].name.as_str()), (&one, "work"));
        assert_eq!(keys[1].name, "a[31mb");
        assert_eq!(keys_of(list_answer(&[])).unwrap(), []);
    }

    /// Ложные длины и числа — это сбой агента, а не паника и не лишняя память.
    #[test]
    fn an_answer_that_lies_is_refused() {
        let mut many = list_answer(&[(&blob("ssh-rsa"), "x")]);
        many[1..5].copy_from_slice(&u32::MAX.to_be_bytes());
        let whole = list_answer(&[(&blob("ssh-rsa"), "x")]);
        let mut long = vec![IDENTITIES_ANSWER, 0, 0, 0, 1];
        long.extend_from_slice(&u32::MAX.to_be_bytes());
        for reply in [
            many,
            whole[..whole.len() - 1].to_vec(),
            long,
            vec![IDENTITIES_ANSWER],
            vec![FAILURE],
            vec![0; ANSWER_LIMIT + 1],
        ] {
            let failure = keys_of(reply).unwrap_err();
            assert!(
                matches!(failure, AgentFailure::Unavailable(_)),
                "{failure:?}"
            );
        }
    }

    #[test]
    fn a_missing_agent_names_its_address() {
        let agent = Agent::at(Some("/nonexistent/agent")).unwrap();
        let AgentFailure::Unavailable(detail) = agent.keys(shortly()).unwrap_err() else {
            panic!("the agent does not exist");
        };
        assert!(detail.starts_with("/nonexistent/agent: "), "{detail}");
    }

    #[test]
    fn a_silent_agent_is_waited_for_only_so_long() {
        let fake = FakeAgent::with_key(&blob("ssh-rsa"), None);
        let agent = Agent::at(Some(&fake.path())).unwrap();
        let started = Instant::now();
        assert_eq!(
            agent.sign(&blob("ssh-rsa"), b"data", 0, shortly()),
            Err(AgentFailure::Silent(Duration::from_millis(500)))
        );
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn waiting_ends_when_the_operation_is_cancelled() {
        let fake = FakeAgent::with_key(&blob("ssh-rsa"), None);
        let agent = Agent::at(Some(&fake.path())).unwrap();
        let token = Arc::new(AtomicBool::new(false));
        let flag = token.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let wait = Wait {
            limit: Duration::from_secs(30),
            cancellation: Some(&token),
        };
        assert_eq!(
            agent.sign(&blob("ssh-rsa"), b"data", 0, wait),
            Err(AgentFailure::Cancelled)
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_refusal_and_nonsense_are_not_a_signature() {
        for (reply, wanted) in [
            (vec![FAILURE], ""),
            (vec![SIGN_RESPONSE, 0, 0, 0, 9, 1], "not a signature"),
            (signature_answer("ssh-rsa", b""), "not a signature"),
        ] {
            let fake = FakeAgent::with_key(&blob("ssh-rsa"), Some(reply));
            let agent = Agent::at(Some(&fake.path())).unwrap();
            let Err(AgentFailure::Refused(detail)) =
                agent.sign(&blob("ssh-rsa"), b"data", 0, shortly())
            else {
                panic!("nothing was signed");
            };
            assert!(
                detail.contains(wanted) && detail.is_empty() == wanted.is_empty(),
                "{detail}"
            );
        }
    }

    #[test]
    fn a_key_is_found_by_its_data() {
        let fake = FakeAgent::with_key(&blob("ssh-rsa"), None);
        let agent = Agent::at(Some(&fake.path())).unwrap();
        assert_eq!(agent.ensure_key(&blob("ssh-rsa"), shortly()), Ok(()));
        assert_eq!(
            agent.ensure_key(&blob("ssh-ed25519"), shortly()),
            Err(AgentFailure::KeyMissing)
        );
    }

    #[test]
    fn the_form_sees_every_key_and_every_reason() {
        let certificate = blob("ssh-rsa-cert-v01@openssh.com");
        let answer = list_answer(&[(&blob("ssh-rsa"), "work"), (&certificate, "signed")]);
        let fake = FakeAgent::new(move |_| Some(answer.clone()));
        let found = list(Some(&fake.path()), None);
        assert_eq!(found.state, AgentState::Listed);
        assert_eq!(found.address, Some(fake.path()));
        let usage: Vec<_> = found.keys.iter().map(|key| key.usage).collect();
        assert_eq!(usage, [KeyUse::Usable, KeyUse::Certificate]);
        let print = &found.keys[0].fingerprint;
        assert_eq!(describe(&found.keys[0].public_key), format!("{print} work"));

        assert!(found.known.is_none());

        let chosen = &found.keys[0].public_key;
        let missing = list(Some("/nonexistent/agent"), Some(chosen));
        let known = missing.known.unwrap();
        assert_eq!((&known.fingerprint, known.name.as_str()), (print, "work"));
        assert_eq!(missing.state, AgentState::Unavailable);
        assert!(!missing.detail.is_empty() && missing.keys.is_empty());
    }

    #[test]
    fn a_stored_key_is_read_back() {
        let key = AgentKey {
            blob: blob("ssh-ed25519"),
            name: "my key".to_string(),
        };
        let line = public_line(&key);
        assert!(line.starts_with("ssh-ed25519 ") && line.ends_with(" my key"));
        assert_eq!(blob_of(&line), Some(key.blob));
        let certificate = AgentKey {
            blob: blob("ssh-ed25519-cert-v01@openssh.com"),
            name: String::new(),
        };
        assert_eq!(key_use(&certificate.blob), KeyUse::Certificate);
        assert_eq!(key_use(&blob("ssh-dss")), KeyUse::Unsupported);
        for bad in [
            "",
            "ssh-rsa",
            "ssh-rsa !!!",
            &line.replacen("ssh-ed25519", "ssh-rsa", 1),
            &public_line(&certificate),
        ] {
            assert_eq!(blob_of(bad), None, "{bad}");
        }
    }
}
