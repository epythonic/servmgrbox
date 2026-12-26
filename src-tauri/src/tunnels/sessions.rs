//! Сеансы SSH, по которым идут соединения туннеля.
//!
//! Соединения делят сеансы, а не входят на сервер каждое заново: лишние входы
//! сервер отбрасывает (`MaxStartups`). Но libssh2 открывает в сеансе один канал
//! за раз, и пока сервер ждёт молчащую цель, другой канал не откроется. Поэтому
//! сеансов несколько, и новое соединение берёт тот, который ничего не
//! открывает. Готовым каналам открытие не мешает.

use super::pump::{abandon, SSH_WOULD_BLOCK};
use super::{may_retry, End};
use crate::crash::{survive, CRASHED};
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
/// Сколько ждать этого ответа, если туннель почти ничего не отправлял.
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
/// Самый медленный канал, который ещё считается живым, байт в секунду. Проверка
/// встаёт в очередь за отправленными данными, и на узком канале ответ приходит
/// не скоро.
const SLOWEST_UPLOAD: usize = 16 * 1024;
/// Больше этого ответа не ждать, сколько бы ни было отправлено.
const LONGEST_CHECK: Duration = Duration::from_secs(90);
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

/// Сколько ждать ответа на проверку после отправки `sent` байт.
fn check_patience(sent: usize) -> Duration {
    (CHECK_TIMEOUT + Duration::from_secs((sent / SLOWEST_UPLOAD) as u64)).min(LONGEST_CHECK)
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
    /// С последней проверки данные шли: связь жива.
    moving: AtomicBool,
    /// Сколько байт отправлено с последнего ответа на проверку. Часть их может
    /// ещё лежать в очереди на этом компьютере.
    sent: AtomicUsize,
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
            moving: AtomicBool::new(false),
            sent: AtomicUsize::new(0),
            idle_since: Mutex::new(Instant::now()),
            lost: Mutex::new(None),
            tended: AtomicBool::new(false),
        });
        let tended = link.clone();
        thread::spawn(move || {
            if survive(|| tended.tend()).is_none() {
                tended.lose(CRASHED);
            }
            tended.tended.store(true, Ordering::SeqCst);
        });
        Ok(link)
    }

    /// Жив ли сеанс.
    pub(super) fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// От сервера пришли данные.
    pub(super) fn received(&self) {
        self.moving.store(true, Ordering::SeqCst);
    }

    /// Серверу отправлено `size` байт. Отправка тоже знак жизни: без ответов
    /// сервера она скоро упрётся в полный буфер.
    pub(super) fn sent(&self, size: usize) {
        self.sent.fetch_add(size, Ordering::SeqCst);
        self.moving.store(true, Ordering::SeqCst);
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
    /// не было столько, сколько велит `patience`, или сеанс закрыт.
    fn answered(
        &self,
        patience: impl Fn() -> Duration,
        mut step: impl FnMut() -> Result<ssh2::Channel, ssh2::Error>,
    ) -> Option<Result<ssh2::Channel, ssh2::Error>> {
        let since = Instant::now();
        while self.is_alive() && since.elapsed() < patience() {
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
        let answer = self.answered(
            || OPEN_TIMEOUT,
            || self.session.channel_direct_tcpip(host, port, None),
        );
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
            let answer = link.answered(
                || LATE_ANSWER,
                || link.session.channel_direct_tcpip(&host, port, None),
            );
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
                if !self.moving.swap(false, Ordering::SeqCst) {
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
        // Пока проверка ждёт, отправка продолжается, и срок растёт вместе с ней.
        let answer = self.answered(
            || check_patience(self.sent.load(Ordering::SeqCst)),
            || self.session.channel_session(),
        );
        self.opening.store(false, Ordering::SeqCst);
        if answer.is_some() {
            self.sent.store(0, Ordering::SeqCst);
        }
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
    /// Раньше этого времени дополнительный вход не пробуется; `None` — больше
    /// никогда: сервер отклонил вход или нужен ответ пользователя.
    grow_after: Mutex<Option<Instant>>,
}

impl Pool {
    /// Начинает с одного сеанса.
    pub(super) fn new(client: SshClient) -> Result<Self, String> {
        Ok(Self {
            links: Mutex::new(vec![Link::new(client)?]),
            growing: AtomicBool::new(false),
            grow_after: Mutex::new(Some(Instant::now())),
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
    /// сервер ещё раз через `connect`, но не больше предела. Входа соединение не
    /// ждёт: прежний сеанс может освободиться раньше.
    pub(super) fn open(
        self: &Arc<Self>,
        host: &str,
        port: u16,
        connect: impl Fn() -> Result<SshClient, String> + Clone + Send + 'static,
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
                self.grow(connect.clone());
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

    /// Начинает ещё один вход на сервер в своём потоке. Неудача не страшна:
    /// прежние сеансы работают. Отклонённый вход не повторяется: новые sshd
    /// после неудачных попыток закрывают адрес на время.
    fn grow(
        self: &Arc<Self>,
        connect: impl FnOnce() -> Result<SshClient, String> + Send + 'static,
    ) {
        let due = lock(&self.grow_after).is_some_and(|after| after <= Instant::now());
        if !due || self.growing.swap(true, Ordering::SeqCst) {
            return;
        }
        let pool = self.clone();
        thread::spawn(move || {
            match connect().and_then(Link::new) {
                Ok(link) => {
                    let mut links = lock(&pool.links);
                    // Пока шёл вход, туннель могли остановить.
                    if links.is_empty() {
                        link.close();
                    } else {
                        links.push(link);
                    }
                }
                Err(error) => {
                    *lock(&pool.grow_after) =
                        may_grow_again(error).then(|| Instant::now() + GROW_PAUSE);
                }
            }
            pool.growing.store(false, Ordering::SeqCst);
        });
    }
}

/// Пробовать ли дополнительный вход ещё раз после этой ошибки. Запертое
/// хранилище не отказ сервера: его отопрут, и туннель снова сможет расти.
fn may_grow_again(error: String) -> bool {
    error.starts_with("MASTER_PASSWORD_REQUIRED:")
        || matches!(End::question_or_failure(error), End::Failed(failure) if may_retry(&failure))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Хранилище отопрут, а отклонённый вход и вопрос о ключе повтор не исправит.
    #[test]
    fn a_locked_vault_does_not_end_the_growth() {
        assert!(may_grow_again(
            "MASTER_PASSWORD_REQUIRED: Unlock the credential vault".to_string()
        ));
        assert!(!may_grow_again("HOST_KEY_UNKNOWN:{}".to_string()));
    }

    /// Срок проверки растёт с отправленным, но не бесконечно.
    #[test]
    fn a_check_waits_longer_after_an_upload() {
        assert_eq!(check_patience(0), CHECK_TIMEOUT);
        assert_eq!(check_patience(1000), CHECK_TIMEOUT);
        assert_eq!(check_patience(1024 * 1024), Duration::from_secs(15 + 64));
        assert_eq!(check_patience(usize::MAX), LONGEST_CHECK);
    }
}
