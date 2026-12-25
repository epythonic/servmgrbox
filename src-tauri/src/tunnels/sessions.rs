//! Сеансы SSH, по которым идут соединения туннеля.
//!
//! Соединения делят сеансы, а не входят на сервер каждое заново: лишние входы
//! сервер отбрасывает (`MaxStartups`). Но libssh2 открывает в сеансе один канал
//! за раз, и пока сервер ждёт молчащую цель, другой канал не откроется. Поэтому
//! сеансов несколько, и новое соединение берёт тот, который ничего не
//! открывает. Готовым каналам открытие не мешает.

use super::pump::{abandon, SSH_WOULD_BLOCK};
use crate::models::TunnelRefusalReason;
use crate::ssh::{sanitize_remote_message, SshClient};
use std::io::{ErrorKind, Read};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Сколько сеансов может открыть один туннель.
pub(super) const MAX_LINKS: usize = 8;
/// Сколько ждать занятые сеансы, прежде чем войти на сервер ещё раз.
const GROW_AFTER: Duration = Duration::from_millis(250);
/// После неудачного дополнительного входа новый пробуется не сразу.
const GROW_PAUSE: Duration = Duration::from_secs(10);
/// Сколько клиент ждёт ответа о своей цели.
const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
/// Сколько ждать запоздалого ответа, прежде чем счесть сеанс мёртвым. Система
/// сервера сдаётся раньше.
const LATE_ANSWER: Duration = Duration::from_secs(180);
/// Как часто читать сеанс, в котором может не быть ни одного соединения.
const HEARTBEAT: Duration = Duration::from_millis(250);
/// Как часто проверять ответом сервера, что связь жива.
const CHECK_INTERVAL: Duration = Duration::from_secs(20);
/// Сколько ждать этого ответа.
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
/// Через сколько закрывать лишний сеанс без соединений.
const IDLE_LINK: Duration = Duration::from_secs(60);
/// Пауза между попытками продолжить начатую операцию.
const STEP: Duration = Duration::from_millis(4);

/// Замок, который не боится паники в другом потоке: данные под ним
/// меняются целиком.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Отказ в канале: причина и сообщение, если оно что-то добавляет.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refused {
    pub reason: TunnelRefusalReason,
    pub detail: String,
}

/// Причина отказа по ошибке libssh2; `None`, если это не ответ сервера, а сбой
/// самого сеанса. Причину сервера в этой версии libssh2 видно только словами,
/// но слова её собственные, а не сервера.
fn refusal(error: &ssh2::Error) -> Option<Refused> {
    const CHANNEL_FAILURE: ssh2::ErrorCode = ssh2::ErrorCode::Session(-21);
    if error.code() != CHANNEL_FAILURE {
        return None;
    }
    let forbidden = ["administratively prohibited", "unknown channel type"]
        .iter()
        .any(|words| error.message().contains(words));
    Some(Refused {
        reason: if forbidden {
            TunnelRefusalReason::Forbidden
        } else {
            TunnelRefusalReason::Unreachable
        },
        detail: String::new(),
    })
}

/// Чем закончилось открытие канала.
pub(super) enum Opened {
    /// Канал к цели и его место в сеансе.
    Channel(ssh2::Channel, Seat),
    Refused(Refused),
    /// Сеанс закончился раньше ответа: туннель остановили или связь потеряна.
    Gone,
}

/// Один сеанс SSH. Сессия в нём неблокирующая.
pub(super) struct Link {
    session: ssh2::Session,
    /// Снимается, когда сеанс потерян или больше не нужен: все его соединения
    /// заканчиваются.
    pub(super) alive: AtomicBool,
    /// Идёт открытие канала: другое начинать нельзя.
    opening: AtomicBool,
    channels: AtomicUsize,
    /// С последней проверки от сервера приходили данные: связь жива.
    pub(super) heard: AtomicBool,
    /// Когда сеанс остался без соединений.
    idle_since: Mutex<Instant>,
    /// Почему сеанс потерян; `None`, если жив или закрыт нами.
    lost: Mutex<Option<String>>,
    /// Поток присмотра закончился и сессию больше не трогает.
    tended: AtomicBool,
}

impl Link {
    /// Берёт соединение, вход на котором выполнен, и начинает за ним следить.
    pub(super) fn new(mut client: SshClient) -> Result<Arc<Self>, String> {
        client.set_nonblocking()?;
        let link = Arc::new(Self {
            session: client.session_mut().clone(),
            alive: AtomicBool::new(true),
            opening: AtomicBool::new(false),
            channels: AtomicUsize::new(0),
            heard: AtomicBool::new(false),
            idle_since: Mutex::new(Instant::now()),
            lost: Mutex::new(None),
            tended: AtomicBool::new(false),
        });
        let tended = link.clone();
        thread::spawn(move || {
            tended.tend();
            tended.tended.store(true, Ordering::SeqCst);
        });
        Ok(link)
    }

    /// Жив ли сеанс.
    pub(super) fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Почему сеанс потерян.
    pub(super) fn lost(&self) -> Option<String> {
        lock(&self.lost).clone()
    }

    /// Закрывает сеанс, который потерян: соединения по нему уже не пойдут.
    pub(super) fn lose(&self, detail: &str) {
        lock(&self.lost).get_or_insert_with(|| sanitize_remote_message(detail));
        self.alive.store(false, Ordering::SeqCst);
    }

    /// Закрывает сеанс по своей воле.
    pub(super) fn close(&self) {
        self.alive.store(false, Ordering::SeqCst);
    }

    /// Ждёт, пока сеансом перестанут пользоваться все потоки, но не дольше
    /// `limit`. Нужно перед последними словами серверу.
    pub(super) fn settle(&self, limit: Duration) {
        let until = Instant::now() + limit;
        while Instant::now() < until
            && !(self.tended.load(Ordering::SeqCst) && self.channels.load(Ordering::SeqCst) == 0)
        {
            thread::sleep(STEP);
        }
    }

    /// Занимает право открыть канал.
    fn reserve(&self) -> bool {
        self.is_alive()
            && self
                .opening
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }

    /// Повторяет шаг открытия канала, пока сервер не ответит. `None` — ответа
    /// нет до срока или сеанс закрыт.
    fn answered(
        &self,
        until: Instant,
        mut step: impl FnMut() -> Result<ssh2::Channel, ssh2::Error>,
    ) -> Option<Result<ssh2::Channel, ssh2::Error>> {
        while self.is_alive() && Instant::now() < until {
            match step() {
                Err(error) if error.code() == SSH_WOULD_BLOCK => thread::sleep(STEP),
                answer => return Some(answer),
            }
        }
        None
    }

    /// Открывает канал к цели. Право уже занято; оно освобождается с ответом
    /// сервера, даже если клиент его не дождался: бросить начатое нельзя.
    fn open(self: &Arc<Self>, host: &str, port: u16) -> Opened {
        let seat = Seat::take(self);
        let answer = self.answered(Instant::now() + OPEN_TIMEOUT, || {
            self.session.channel_direct_tcpip(host, port, None)
        });
        if let Some(answer) = answer {
            self.opening.store(false, Ordering::SeqCst);
            return match answer {
                Ok(channel) => Opened::Channel(channel, seat),
                Err(error) => refusal(&error).map_or_else(
                    || {
                        self.lose(error.message());
                        Opened::Gone
                    },
                    Opened::Refused,
                ),
            };
        }
        if !self.is_alive() {
            return Opened::Gone;
        }
        let (link, host) = (self.clone(), host.to_string());
        thread::spawn(move || {
            let _seat = seat;
            let answer = link.answered(Instant::now() + LATE_ANSWER, || {
                link.session.channel_direct_tcpip(&host, port, None)
            });
            match answer {
                Some(Ok(channel)) => abandon(channel, &link.alive),
                Some(Err(error)) if refusal(&error).is_none() => link.lose(error.message()),
                Some(Err(_)) => {}
                None if link.is_alive() => link.lose(NO_ANSWER),
                None => {}
            }
            link.opening.store(false, Ordering::SeqCst);
        });
        Opened::Refused(silent())
    }

    /// Присматривает за сеансом до его конца.
    ///
    /// Сеанс без соединений никто не читает, а сервер может прислать проверку и
    /// ждать ответа (`ClientAliveInterval`) или закрыть связь. Поэтому в сеансе
    /// открыт пустой канал: чтение из него разбирает всё пришедшее. Молчание
    /// чтением не обнаружить, и раз в `CHECK_INTERVAL` сервер должен ответить
    /// на открытие ещё одного пустого канала; отказ — тоже ответ.
    fn tend(self: &Arc<Self>) {
        let mut heartbeat = self.round_trip();
        let mut next_check = Instant::now() + CHECK_INTERVAL;
        let mut chunk = [0; 1024];
        while self.is_alive() {
            thread::sleep(HEARTBEAT);
            if let Some(channel) = heartbeat.as_mut() {
                match channel.read(&mut chunk) {
                    Err(error)
                        if !matches!(
                            error.kind(),
                            ErrorKind::WouldBlock | ErrorKind::Interrupted
                        ) =>
                    {
                        self.lose(&error.to_string());
                    }
                    _ if channel.eof() => heartbeat = None,
                    _ => {}
                }
            }
            if Instant::now() >= next_check && self.is_alive() {
                next_check = Instant::now() + CHECK_INTERVAL;
                if !self.heard.swap(false, Ordering::SeqCst) {
                    match self.round_trip() {
                        // Прежний закрыл сервер или в первый раз было занято.
                        Some(channel) if heartbeat.is_none() => heartbeat = Some(channel),
                        Some(channel) => abandon(channel, &self.alive),
                        None => {}
                    }
                }
            }
        }
    }

    /// Открывает пустой канал; без ответа сервера сеанс считается потерянным.
    /// Если право открывать занято, сервер и так должен ответ: его ждёт `open`.
    fn round_trip(&self) -> Option<ssh2::Channel> {
        if !self.reserve() {
            return None;
        }
        let answer = self.answered(Instant::now() + CHECK_TIMEOUT, || {
            self.session.channel_session()
        });
        self.opening.store(false, Ordering::SeqCst);
        match answer {
            Some(Ok(channel)) => return Some(channel),
            Some(Err(error)) if refusal(&error).is_none() => self.lose(error.message()),
            Some(Err(_)) => {}
            None if self.is_alive() => self.lose(NO_ANSWER),
            None => {}
        }
        None
    }
}

/// Чем объясняется потеря молчащего сеанса.
const NO_ANSWER: &str = "The server stopped answering";

/// Отказ клиенту, который не дождался ответа о цели.
fn silent() -> Refused {
    Refused {
        reason: TunnelRefusalReason::Silent,
        detail: String::new(),
    }
}

/// Место соединения в сеансе; освобождается вместе со значением.
pub(super) struct Seat(pub(super) Arc<Link>);

impl Seat {
    /// Занимает место.
    pub(super) fn take(link: &Arc<Link>) -> Self {
        link.channels.fetch_add(1, Ordering::SeqCst);
        Self(link.clone())
    }
}

impl Drop for Seat {
    /// Освобождает место и запоминает, когда сеанс опустел.
    fn drop(&mut self) {
        if self.0.channels.fetch_sub(1, Ordering::SeqCst) == 1 {
            *lock(&self.0.idle_since) = Instant::now();
        }
    }
}

/// Сеансы одного локального туннеля.
pub(super) struct Pool {
    links: Mutex<Vec<Arc<Link>>>,
    /// Идёт дополнительный вход: второй одновременно не нужен.
    growing: AtomicBool,
    /// Раньше этого времени дополнительный вход не пробуется.
    grow_after: Mutex<Instant>,
}

impl Pool {
    /// Начинает с одного сеанса.
    pub(super) fn new(client: SshClient) -> Result<Self, String> {
        Ok(Self {
            links: Mutex::new(vec![Link::new(client)?]),
            growing: AtomicBool::new(false),
            grow_after: Mutex::new(Instant::now()),
        })
    }

    /// Почему связь потеряна; `None`, пока все сеансы живы. Сеть у сеансов
    /// одна, поэтому потеря любого — потеря связи.
    pub(super) fn lost(&self) -> Option<String> {
        lock(&self.links).iter().find_map(|link| link.lost())
    }

    /// Закрывает все сеансы вместе с соединениями.
    pub(super) fn close(&self) {
        for link in lock(&self.links).drain(..) {
            link.close();
        }
    }

    /// Закрывает лишние сеансы, которые давно пусты. Первый остаётся всегда.
    pub(super) fn prune(&self) {
        let mut first = true;
        lock(&self.links).retain(|link| {
            let keep = std::mem::take(&mut first)
                || link.channels.load(Ordering::SeqCst) > 0
                || lock(&link.idle_since).elapsed() < IDLE_LINK
                // Право остаётся за закрываемым: начать в нём новое нельзя.
                || !link.reserve();
            if !keep {
                link.close();
            }
            keep
        });
    }

    /// Открывает канал к цели в свободном сеансе. Если все заняты, входит на
    /// сервер ещё раз через `connect`, но не больше предела.
    pub(super) fn open(
        &self,
        host: &str,
        port: u16,
        connect: impl Fn() -> Result<SshClient, String>,
    ) -> Opened {
        let until = Instant::now() + OPEN_TIMEOUT;
        let mut waiting_since = Instant::now();
        while Instant::now() < until {
            let (free, count) = self.free_link();
            if let Some(link) = free {
                return link.open(host, port);
            }
            if count == 0 {
                return Opened::Gone;
            }
            if waiting_since.elapsed() >= GROW_AFTER && count < MAX_LINKS {
                self.grow(&connect);
                waiting_since = Instant::now();
            }
            thread::sleep(STEP);
        }
        Opened::Refused(silent())
    }

    /// Свободный сеанс с наименьшим числом соединений, в котором право открыть
    /// канал уже занято, и число всех сеансов.
    fn free_link(&self) -> (Option<Arc<Link>>, usize) {
        let mut links = lock(&self.links).clone();
        links.sort_by_key(|link| link.channels.load(Ordering::SeqCst));
        let count = links.len();
        (links.into_iter().find(|link| link.reserve()), count)
    }

    /// Входит на сервер ещё раз. Неудача не страшна: прежние сеансы работают.
    fn grow(&self, connect: &impl Fn() -> Result<SshClient, String>) {
        if *lock(&self.grow_after) > Instant::now() || self.growing.swap(true, Ordering::SeqCst) {
            return;
        }
        match connect().and_then(Link::new) {
            Ok(link) => {
                let mut links = lock(&self.links);
                // Пока шёл вход, туннель могли остановить.
                if links.is_empty() {
                    link.close();
                } else {
                    links.push(link);
                }
            }
            Err(_) => *lock(&self.grow_after) = Instant::now() + GROW_PAUSE,
        }
        self.growing.store(false, Ordering::SeqCst);
    }
}
