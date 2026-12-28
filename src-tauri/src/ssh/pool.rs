//! Открытые соединения с серверами. У сервера их до трёх, по одному на каждое
//! назначение; соединение открывается при первом обращении и держится, пока
//! сервер не отключат.
//!
//! Каждому соединению отведено место ([`Slot`]) с явным состоянием. Работа берёт
//! соединение с места, а закончив, возвращает. Остальные ждут на месте, поэтому
//! сервер, к которому обратились сразу несколько экранов, видит один вход, а
//! отказ во входе — один на всех, кто его ждал.

use super::exec::COMMAND_TIMEOUT;
use super::host_key::REVOKED;
use super::operations::{Cancellation, Operation};
use super::{set_patience, SshClient};
use crate::models::ServerProfile;
use crate::server_call::ServerCall;
use crate::ssh::Limits;
use crate::storage::Store;
use crate::AppError;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

/// Сколько ждать ответа от соединения, которое давно открыто, перед работой.
const PROBE_PATIENCE: Duration = Duration::from_secs(8);
/// Сколько раз подключаться, если связь срывается.
const CONNECT_TRIES: u32 = 2;
/// Сколько отдыхать между попытками.
const RETRY_PAUSE: Duration = Duration::from_millis(220);
/// Как часто тот, кто ждёт соединения, проверяет, не отменили ли его самого.
const CANCEL_CHECK: Duration = Duration::from_millis(50);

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

/// Соединение, которое умеет держать пул. Отделено от SSH, чтобы правила пула
/// проверялись без сети.
pub(super) trait Pooled {
    /// Отвечает ли сервер: спрашивают перед работой на открытом раньше
    /// соединении. Ошибка — вопрос отменили, и о соединении ничего не известно.
    fn answers(&mut self, cancellation: &Cancellation) -> Result<bool, AppError>;
    /// Осталась ли связь после работы, которая закончилась ошибкой.
    fn is_alive(&mut self) -> bool;
    /// Закрывает соединение, не дожидаясь сервера.
    fn close(self);
}

/// Чьё соединение и для чего.
#[derive(Clone, Copy)]
pub(super) struct Place<'a> {
    pub server_id: &'a str,
    pub purpose: ConnectionUse,
    /// То, от чего соединение зависит (`profile_key`).
    pub profile_key: &'a str,
}

/// Что сейчас на месте.
enum State<C> {
    /// Соединения ещё нет: его откроет первый пришедший.
    Vacant,
    /// Первый пришедший подключается.
    Opening,
    /// Соединение открыто и свободно.
    Idle(C),
    /// Соединение открыто, на нём работают.
    Working,
    /// Соединения здесь больше не будет: следующему нужно новое место.
    Over(Ending),
}

/// Почему место закончилось.
enum Ending {
    /// Соединение перестало отвечать или осталось неизвестно в каком виде.
    Broken,
    /// Подключиться не вышло. Причину получают все, кто ждал.
    Refused(AppError),
}

/// Состояние места и то, нужно ли оно ещё.
struct Seat<C> {
    state: State<C>,
    /// Сервер отключил пользователь: кто соединение уже взял, тот доработает, а
    /// остальные его не получат и заново не подключатся.
    is_disconnected: bool,
}

impl<C: Pooled> Seat<C> {
    /// Ошибка, если сервер отключили: новой работы на этом месте не будет.
    fn still_wanted(&self) -> Result<(), AppError> {
        if self.is_disconnected {
            return Err("The connection to the server was closed".into());
        }
        Ok(())
    }
}

/// Место одного соединения.
struct Slot<C: Pooled> {
    profile_key: String,
    seat: Mutex<Seat<C>>,
    changed: Condvar,
}

impl<C: Pooled> Slot<C> {
    /// Пустое место.
    fn new(profile_key: &str) -> Arc<Self> {
        Arc::new(Self {
            profile_key: profile_key.to_string(),
            seat: Mutex::new(Seat {
                state: State::Vacant,
                is_disconnected: false,
            }),
            changed: Condvar::new(),
        })
    }

    /// Меняет состояние и будит всех, кто ждёт. Соединение, возвращённое после
    /// отключения сервера, закрывается.
    fn set(&self, next: State<C>) {
        let mut seat = lock(&self.seat);
        let unneeded = match next {
            State::Idle(client) if seat.is_disconnected => {
                seat.state = State::Over(Ending::Broken);
                Some(client)
            }
            next => {
                seat.state = next;
                None
            }
        };
        drop(seat);
        self.changed.notify_all();
        if let Some(client) = unneeded {
            client.close();
        }
    }

    /// Отключает место: свободное соединение закрывается сразу, занятое — когда его
    /// вернут.
    fn disconnect(&self) {
        let mut seat = lock(&self.seat);
        seat.is_disconnected = true;
        let left = match seat.state {
            State::Idle(_) => std::mem::replace(&mut seat.state, State::Over(Ending::Broken)),
            _ => State::Vacant,
        };
        drop(seat);
        self.changed.notify_all();
        if let State::Idle(client) = left {
            client.close();
        }
    }

    /// Годится ли место для соединения с этим профилем.
    fn suits(&self, profile_key: &str) -> bool {
        self.profile_key == profile_key && !matches!(lock(&self.seat).state, State::Over(_))
    }

    /// Есть ли здесь открытое соединение, свободное или занятое.
    fn is_open(&self) -> bool {
        matches!(lock(&self.seat).state, State::Idle(_) | State::Working)
    }

    /// Ждёт своей очереди и занимает место. `None` — пока ждали, соединение
    /// сломалось: нужно другое место.
    fn take(self: &Arc<Self>, cancellation: &Cancellation) -> Result<Option<Taken<C>>, AppError> {
        let mut seat = lock(&self.seat);
        loop {
            cancellation.check()?;
            seat.still_wanted()?;
            match std::mem::replace(&mut seat.state, State::Working) {
                State::Idle(client) => {
                    return Ok(Some(Taken::Open(Lease {
                        slot: self.clone(),
                        client: Some(client),
                    })))
                }
                State::Vacant => {
                    seat.state = State::Opening;
                    return Ok(Some(Taken::Vacant(Opening {
                        slot: self.clone(),
                        leaves: Some(State::Over(Ending::Broken)),
                    })));
                }
                State::Over(ending) => {
                    let answer = match &ending {
                        Ending::Broken => Ok(None),
                        Ending::Refused(error) => Err(error.clone()),
                    };
                    seat.state = State::Over(ending);
                    return answer;
                }
                busy @ (State::Opening | State::Working) => seat.state = busy,
            }
            seat = self
                .changed
                .wait_timeout(seat, CANCEL_CHECK)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl<C: Pooled> Drop for Slot<C> {
    /// Закрывает соединение, которое больше никому не понадобится.
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Занятое место.
enum Taken<C: Pooled> {
    /// С соединением, открытым раньше.
    Open(Lease<C>),
    /// Пустое: соединение надо открыть.
    Vacant(Opening<C>),
}

/// Право открыть соединение на пустом месте.
struct Opening<C: Pooled> {
    slot: Arc<Slot<C>>,
    /// Что останется на месте, если соединение так и не появится. Без решения —
    /// сломанное место: подключение оборвалось паникой.
    leaves: Option<State<C>>,
}

impl<C: Pooled> Opening<C> {
    /// Подключается, при сбое связи — не больше `tries` раз. Если сервер за это время
    /// отключили, соединение закрывается, а работа не начинается: у сервера мог
    /// смениться адрес.
    fn open(
        mut self,
        connect: &mut impl FnMut() -> Result<C, AppError>,
        tries: u32,
        cancellation: &Cancellation,
    ) -> Result<Lease<C>, AppError> {
        let mut answer = connect();
        for _ in 1..tries {
            if !answer.as_ref().is_err_and(is_worth_another_try) {
                break;
            }
            thread::sleep(RETRY_PAUSE);
            answer = cancellation
                .check()
                .and_then(|()| lock(&self.slot.seat).still_wanted())
                .and_then(|()| connect());
        }
        let wanted = lock(&self.slot.seat).still_wanted();
        match answer {
            Ok(client) => {
                if let Err(error) = wanted {
                    client.close();
                    return Err(error);
                }
                self.leaves = Some(State::Working);
                Ok(Lease {
                    slot: self.slot.clone(),
                    client: Some(client),
                })
            }
            Err(error) => {
                // Отменил себя один из ждавших, или он читал без человека: остальным
                // сервер ещё нужен, и подключиться они могут сами.
                self.leaves = Some(match &error {
                    AppError::Cancelled { .. } | AppError::NeedsPerson { .. } => State::Vacant,
                    _ => State::Over(Ending::Refused(error.clone())),
                });
                Err(error)
            }
        }
    }
}

impl<C: Pooled> Drop for Opening<C> {
    fn drop(&mut self) {
        if let Some(state) = self.leaves.take() {
            self.slot.set(state);
        }
    }
}

/// Соединение, взятое с места. Возвращается само, кроме оставленного паникой: в
/// каком оно состоянии, неизвестно.
pub(super) struct Lease<C: Pooled> {
    slot: Arc<Slot<C>>,
    /// Пусто только у того, кто от соединения отказался.
    client: Option<C>,
}

impl<C: Pooled> Lease<C> {
    /// Само соединение.
    pub(super) fn client(&mut self) -> &mut C {
        // `discard` забирает соединение вместе с самой `Lease`, поэтому до конца
        // её жизни оно на месте.
        self.client
            .as_mut()
            .expect("the lease still holds its connection")
    }

    /// Закрывает соединение, которое больше не годится.
    pub(super) fn discard(mut self) {
        if let Some(client) = self.client.take() {
            client.close();
        }
    }
}

impl<C: Pooled> Drop for Lease<C> {
    fn drop(&mut self) {
        self.slot.set(match self.client.take() {
            Some(client) if !thread::panicking() => State::Idle(client),
            broken => {
                if let Some(client) = broken {
                    client.close();
                }
                State::Over(Ending::Broken)
            }
        });
    }
}

/// Места одного сервера.
type ServerSlots<C> = HashMap<ConnectionUse, Arc<Slot<C>>>;

/// Места всех серверов.
pub(super) struct Pool<C: Pooled> {
    servers: Mutex<HashMap<String, ServerSlots<C>>>,
}

impl<C: Pooled> Pool<C> {
    /// Пул без соединений.
    pub(super) fn new() -> Self {
        Self {
            servers: Mutex::default(),
        }
    }

    /// Место для этого соединения. Законченное и открытое с другим профилем
    /// заменяется пустым; кто на прежнем работает, тот доработает.
    fn slot(&self, place: Place<'_>) -> Arc<Slot<C>> {
        let mut servers = lock(&self.servers);
        let slots = servers.entry(place.server_id.to_string()).or_default();
        let current = slots.get(&place.purpose);
        if let Some(slot) = current.filter(|slot| slot.suits(place.profile_key)) {
            return slot.clone();
        }
        let slot = Slot::new(place.profile_key);
        let replaced = slots.insert(place.purpose, slot.clone());
        // Прежнее соединение закрывается, когда список уже свободен.
        drop(servers);
        drop(replaced);
        slot
    }

    /// Даёт живое соединение: открытое раньше и ответившее или новое.
    fn lease(
        &self,
        place: Place<'_>,
        cancellation: &Cancellation,
        mut connect: impl FnMut() -> Result<C, AppError>,
    ) -> Result<Lease<C>, AppError> {
        let mut tries = CONNECT_TRIES;
        loop {
            match self.slot(place).take(cancellation)? {
                None => {}
                Some(Taken::Vacant(opening)) => {
                    return opening.open(&mut connect, tries, cancellation)
                }
                Some(Taken::Open(mut lease)) => {
                    if lease.client().answers(cancellation)? {
                        return Ok(lease);
                    }
                    lease.discard();
                    // Мёртвое соединение — уже одна неудача.
                    tries = CONNECT_TRIES - 1;
                }
            }
        }
    }

    /// Выполняет работу на живом соединении. Работа выполняется не больше одного
    /// раза: повторяют только подключение.
    pub(super) fn run<T>(
        &self,
        place: Place<'_>,
        cancellation: &Cancellation,
        connect: impl FnMut() -> Result<C, AppError>,
        work: impl FnOnce(&mut C) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        let mut lease = self.lease(place, cancellation, connect)?;
        let result = work(lease.client());
        let is_lost = result
            .as_ref()
            .is_err_and(|error| !error.is_cancelled() && !lease.client().is_alive());
        if is_lost {
            lease.discard();
        }
        result
    }

    /// Открыто ли это соединение.
    pub(super) fn is_open(&self, place: Place<'_>) -> bool {
        self.open_slot(place).is_some()
    }

    /// Место с открытым соединением.
    fn open_slot(&self, place: Place<'_>) -> Option<Arc<Slot<C>>> {
        lock(&self.servers)
            .get(place.server_id)?
            .get(&place.purpose)
            .filter(|slot| slot.profile_key == place.profile_key && slot.is_open())
            .cloned()
    }

    /// Берёт соединение, если оно уже открыто; само ничего не открывает. Ошибка —
    /// ожидание отменили.
    pub(super) fn lease_open(
        &self,
        place: Place<'_>,
        cancellation: &Cancellation,
    ) -> Result<Option<Lease<C>>, AppError> {
        let Some(slot) = self.open_slot(place) else {
            return Ok(None);
        };
        match slot.take(cancellation) {
            Ok(Some(Taken::Open(lease))) => Ok(Some(lease)),
            Err(error) if error.is_cancelled() => Err(error),
            _ => Ok(None),
        }
    }

    /// Закрывает соединения сервера. Свободное закрывается сразу. Занятое не
    /// рвётся: изменяющую команду нельзя обрывать на полпути. Кто соединения ещё
    /// ждал, получает ошибку: после отключения ничего нового не начинается.
    pub(super) fn disconnect(&self, server_id: &str) {
        let slots = lock(&self.servers).remove(server_id).unwrap_or_default();
        for slot in slots.into_values() {
            slot.disconnect();
        }
    }
}

/// Запирает данные пула. Паника их не портит: под замком только меняют значение
/// целиком.
fn lock<T>(data: &Mutex<T>) -> MutexGuard<'_, T> {
    data.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Стоит ли сразу попробовать подключиться ещё раз. Отказ во входе и негодный
/// ключ повтором не исправить, а сервер считает неудачные входы.
fn is_worth_another_try(error: &AppError) -> bool {
    match error {
        AppError::ConnectionFailed(failure) => !failure.step.needs_user(),
        AppError::NeedsPerson { .. } => false,
        AppError::Message { message } => !message.contains(REVOKED),
        other => !other.is_cancelled() && !other.is_question(),
    }
}

/// Соединения приложения.
static CONNECTIONS: LazyLock<Pool<SshClient>> = LazyLock::new(Pool::new);

/// Соединения приложения для визита обхода: он пользуется тем, что открыл
/// пользователь.
pub(super) fn connections() -> &'static Pool<SshClient> {
    &CONNECTIONS
}

impl Pooled for SshClient {
    fn answers(&mut self, cancellation: &Cancellation) -> Result<bool, AppError> {
        self.set_cancellation(cancellation.clone());
        // Без своего срока мёртвая связь, например после сна, держала бы экран
        // столько, сколько терпят обычную команду.
        set_patience(&self.session, PROBE_PATIENCE);
        let answer = self.exec_within(":", Limits::of_output(1024).with_silence(PROBE_PATIENCE));
        set_patience(&self.session, COMMAND_TIMEOUT);
        self.clear_cancellation();
        match answer {
            Err(error) if error.is_cancelled() => Err(error),
            answer => Ok(answer.is_ok_and(|output| output.exit_code == 0)),
        }
    }

    fn is_alive(&mut self) -> bool {
        self.connection_is_usable()
    }

    fn close(self) {
        self.disconnect();
    }
}

impl SshClient {
    /// Выполняет работу операции, отмену которой могут попросить. Отменённая до
    /// начала не начинается вовсе.
    fn perform<T>(
        &mut self,
        cancellation: &Cancellation,
        work: impl FnOnce(&mut Self) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        cancellation.check()?;
        self.set_cancellation(cancellation.clone());
        self.take_committed();
        let result = work(self);
        self.clear_cancellation();
        settle(result, self.take_committed(), cancellation)
    }
}

/// Решает, что вернуть вызывающему после операции. Отменённая операция
/// отвечает «отменено», даже если успела завершиться: её результат никому не
/// нужен. Исключение — операция, начавшая замену на сервере (`committed`):
/// замену уже не отменить, и вызывающий обязан узнать, чем она закончилась.
fn settle<T>(
    result: Result<T, AppError>,
    committed: bool,
    cancellation: &Cancellation,
) -> Result<T, AppError> {
    let value = result?;
    if !committed {
        cancellation.check()?;
    }
    Ok(value)
}

/// Выполняет чтение или короткое действие на соединении экранов.
pub(crate) fn with_client<T>(
    call: &ServerCall,
    work: impl FnOnce(&mut SshClient, &ServerProfile) -> Result<T, AppError>,
) -> Result<T, AppError> {
    with_connection(
        call,
        ConnectionUse::Screens,
        SshClient::connect_with_cancellation,
        work,
    )
}

/// Выполняет чтение на том же соединении, когда у приложения никого нет: не
/// задаёт вопросов и не просит агента о подписи. Если без этого к серверу не
/// подключиться, ошибка — `AppError::NEEDS_PERSON`.
pub(crate) fn with_client_unattended<T>(
    call: &ServerCall,
    work: impl FnOnce(&mut SshClient, &ServerProfile) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let connect = SshClient::connect_unattended;
    // Вопрос мог достаться от того, кто открывал соединение для экрана.
    with_connection(call, ConnectionUse::Screens, connect, work).map_err(|error| {
        if error.is_question() {
            AppError::NEEDS_PERSON
        } else {
            error
        }
    })
}

/// Выполняет долгую работу на отдельном соединении сервера: пока она идёт,
/// экраны того же сервера продолжают читать и действовать. Две долгие команды
/// одного сервера ждут друг друга.
pub(crate) fn with_long_work_client<T>(
    call: &ServerCall,
    work: impl FnOnce(&mut SshClient, &ServerProfile) -> Result<T, AppError>,
) -> Result<T, AppError> {
    with_connection(
        call,
        ConnectionUse::LongWork,
        SshClient::connect_with_cancellation,
        work,
    )
}

/// Выполняет команду, которую написал пользователь, на её собственном
/// соединении: срока у неё нет.
pub(crate) fn with_command_client<T>(
    call: &ServerCall,
    work: impl FnOnce(&mut SshClient, &ServerProfile) -> Result<T, AppError>,
) -> Result<T, AppError> {
    with_connection(
        call,
        ConnectionUse::Commands,
        SshClient::connect_with_cancellation,
        work,
    )
}

/// Выполняет работу операции на соединении сервера для этого назначения.
/// Отменённая операция отвечает `AppError::CANCELLED`, если не начала замену на
/// сервере. `connect` открывает соединение, если его ещё нет.
fn with_connection<T>(
    call: &ServerCall,
    purpose: ConnectionUse,
    connect: fn(&ServerProfile, &Cancellation, &Store) -> Result<SshClient, AppError>,
    work: impl FnOnce(&mut SshClient, &ServerProfile) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let profile = call.store.get_server(&call.server_id)?;
    let operation = Operation::begin(call.operation_id.as_deref());
    let cancellation = operation.cancellation();
    let place = Place {
        server_id: &call.server_id,
        purpose,
        profile_key: &profile_key(&profile),
    };
    let result = CONNECTIONS.run(
        place,
        cancellation,
        || connect(&profile, cancellation, &call.store),
        |client| client.perform(cancellation, |client| work(client, &profile)),
    );
    if result.is_ok() {
        // Время последнего соединения — только подпись в списке серверов: из-за
        // него удавшаяся работа не становится неудачной.
        let _ = call.store.mark_connected(&call.server_id);
    }
    result
}

/// Закрывает соединения сервера, кроме занятых: те закроются, закончив работу.
pub(crate) fn disconnect_server(server_id: &str) {
    CONNECTIONS.disconnect(server_id);
}

/// То, от чего зависит соединение: сменилось — прежнее уже не годится.
pub(crate) fn profile_key(profile: &ServerProfile) -> String {
    let word = |text: &Option<String>| text.clone().unwrap_or_default();
    // Имя ключа меняет агент, а ключ от этого остаётся тем же.
    let agent_key = word(&profile.agent_key);
    let agent_key = agent_key.split(' ').nth(1).unwrap_or_default();
    [
        &profile.host,
        &profile.port.to_string(),
        &profile.username,
        profile.auth_method.word(),
        &word(&profile.key_path),
        agent_key,
        &word(&profile.agent_path),
        &word(&profile.jump_host_id),
    ]
    .join("\n")
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod live_tests;
