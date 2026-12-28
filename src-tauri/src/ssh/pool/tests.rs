//! Проверки пула без сети: кто открывает соединение, кто ждёт, когда его
//! заменяют и когда закрывают.

use super::*;
use crate::ssh::{ConnectionFailure, ConnectionStep};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

/// Сервер, к которому подключаются тесты.
#[derive(Default)]
struct World {
    /// Сколько раз к нему подключались.
    calls: AtomicUsize,
    /// Соединения, которые закрыты.
    closed: Mutex<Vec<usize>>,
    /// Открытые соединения перестали отвечать.
    is_down: AtomicBool,
}

impl World {
    /// Подключается; номер соединения — которое оно по счёту.
    fn connect(self: &Arc<Self>) -> Result<Fake, AppError> {
        Ok(Fake {
            id: self.call(),
            world: self.clone(),
        })
    }

    /// Считает ещё одну попытку.
    fn call(&self) -> usize {
        self.calls.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Сколько было попыток.
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// Какие соединения закрыты.
    fn closed(&self) -> Vec<usize> {
        lock(&self.closed).clone()
    }
}

/// Подставное соединение.
struct Fake {
    id: usize,
    world: Arc<World>,
}

impl Pooled for Fake {
    fn answers(&mut self, cancellation: &Cancellation) -> Result<bool, AppError> {
        cancellation.check()?;
        Ok(self.is_alive())
    }

    fn is_alive(&mut self) -> bool {
        !self.world.is_down.load(Ordering::SeqCst)
    }

    fn close(self) {
        lock(&self.world.closed).push(self.id);
    }
}

/// Пул и сервер одного теста.
struct Stand {
    pool: Pool<Fake>,
    world: Arc<World>,
}

/// Соединение экранов сервера `web`.
const SCREENS: Place = Place {
    server_id: "web",
    purpose: ConnectionUse::Screens,
    profile_key: "key",
};

impl Stand {
    /// Пустой пул и работающий сервер.
    fn new() -> Self {
        Self {
            pool: Pool::new(),
            world: Arc::default(),
        }
    }

    /// Выполняет работу на соединении этого места.
    fn run<T>(
        &self,
        place: Place<'_>,
        work: impl FnOnce(&mut Fake) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        let connect = || self.world.connect();
        self.pool
            .run(place, &Cancellation::default(), connect, work)
    }

    /// Номер соединения, которое досталось работе.
    fn id(&self, place: Place<'_>) -> usize {
        self.run(place, |client| Ok(client.id)).unwrap()
    }

    /// Чем закончилось подключение, если сервер отвечает этой ошибкой.
    fn refuse(&self, error: &AppError) -> Result<(), AppError> {
        let connect = || {
            self.world.call();
            Err(error.clone())
        };
        self.pool
            .run(SCREENS, &Cancellation::default(), connect, |_| Ok(()))
    }
}

/// Отказ во входе.
fn rejected() -> AppError {
    let profile = crate::ssh::failure::tests::failing_profile("web");
    ConnectionFailure::new(ConnectionStep::Authentication, &profile, "denied").into()
}

/// Ждёт условия, но недолго.
fn eventually(what: impl Fn() -> bool) {
    for _ in 0..200 {
        if what() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("it has never happened");
}

/// Соединение открывается один раз, а у каждого назначения и у каждого сервера
/// оно своё.
#[test]
fn a_connection_is_opened_once_for_each_use() {
    let stand = Stand::new();
    let work = Place {
        purpose: ConnectionUse::LongWork,
        ..SCREENS
    };
    let other = Place {
        server_id: "db",
        ..SCREENS
    };
    assert_eq!(
        [SCREENS, SCREENS, work, other].map(|place| stand.id(place)),
        [1, 1, 2, 3]
    );
    assert_eq!(
        [SCREENS, work, other].map(|place| stand.id(place)),
        [1, 2, 3]
    );
    assert!(stand.world.closed().is_empty());
}

/// Соединение, открытое с прежним профилем, закрывается, и работа идёт на новом.
#[test]
fn a_connection_of_a_changed_profile_is_replaced() {
    let stand = Stand::new();
    assert_eq!(stand.id(SCREENS), 1);
    let changed = Place {
        profile_key: "another host",
        ..SCREENS
    };
    assert!(!stand.pool.is_open(changed));
    assert_eq!(stand.id(changed), 2);
    assert_eq!(stand.world.closed(), [1]);
}

/// Оборванное соединение заменяется до работы, и сама работа выполняется один
/// раз. Если сервер не отвечает и на новое подключение, третьей попытки нет.
#[test]
fn a_dead_connection_is_replaced_before_the_work() {
    let stand = Stand::new();
    assert_eq!(stand.id(SCREENS), 1);
    stand.world.is_down.store(true, Ordering::SeqCst);
    let mut runs = 0;
    let used = stand.run(SCREENS, |client| {
        runs += 1;
        Ok(client.id)
    });
    assert_eq!((used, runs), (Ok(2), 1));
    assert_eq!(stand.world.closed(), [1]);

    let lost = AppError::from("Could not reach web");
    assert_eq!(stand.refuse(&lost), Err(lost));
    assert_eq!(stand.world.calls(), 3);
}

/// Сбой связи пробуется ещё раз, а то, что решает пользователь, — нет: сервер
/// считает неудачные входы.
#[test]
fn only_a_lost_connection_is_tried_twice() {
    for (error, calls) in [
        (AppError::from("Could not reach web"), 2),
        (rejected(), 1),
        (AppError::unknown_key_of("web"), 1),
        (AppError::changed_key_of("web"), 1),
        (AppError::VAULT_LOCKED, 1),
        (AppError::CANCELLED, 1),
        (format!("The key of web {REVOKED}").into(), 1),
    ] {
        let stand = Stand::new();
        assert_eq!(stand.refuse(&error), Err(error.clone()));
        assert_eq!(stand.world.calls(), calls, "{error}");
        // Неудача не запоминается: следующая работа подключается заново.
        assert_eq!(stand.id(SCREENS), calls + 1);
    }
}

/// Удавшаяся вторая попытка — обычное соединение.
#[test]
fn the_second_try_may_succeed() {
    let stand = Stand::new();
    let connect = || match stand.world.calls() {
        0 => {
            stand.world.call();
            Err("Could not reach web".into())
        }
        _ => stand.world.connect(),
    };
    let used = stand
        .pool
        .run(SCREENS, &Cancellation::default(), connect, |client| {
            Ok(client.id)
        });
    assert_eq!(used, Ok(2));
    assert_eq!(stand.id(SCREENS), 2);
}

/// Неудачная работа оставляет живое соединение и закрывает мёртвое.
#[test]
fn a_failed_work_keeps_a_connection_that_is_alive() {
    let stand = Stand::new();
    let failed = |stand: &Stand, error: AppError| stand.run(SCREENS, |_| Err::<(), _>(error));
    failed(&stand, "disk full".into()).unwrap_err();
    assert_eq!(stand.id(SCREENS), 1);
    stand.world.is_down.store(true, Ordering::SeqCst);
    let error = stand.run(SCREENS, |_| Err::<(), _>(AppError::from("broken pipe")));
    assert_eq!(error, Err("broken pipe".into()));
    // Первое заменено перед работой, второе закрыто после неё.
    assert_eq!(stand.world.closed(), [1, 2]);
}

/// Соединение, работа с которым оборвалась паникой, больше не используется.
#[test]
fn a_connection_left_by_a_panic_is_not_reused() {
    let stand = Stand::new();
    let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        stand.run(SCREENS, |_| -> Result<(), AppError> { panic!("a bug") })
    }));
    assert!(crashed.is_err());
    assert_eq!(stand.world.closed(), [1]);
    assert_eq!(stand.id(SCREENS), 2);
}

/// Подключение, оборванное паникой, не запирает место навсегда.
#[test]
fn a_panic_while_connecting_does_not_lock_the_place() {
    let stand = Stand::new();
    let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let connect = || -> Result<Fake, AppError> { panic!("a bug") };
        stand
            .pool
            .run(SCREENS, &Cancellation::default(), connect, |_| Ok(()))
    }));
    assert!(crashed.is_err());
    assert_eq!(stand.id(SCREENS), 1);
}

/// Пришедшие сразу видят один вход: ждут, пока первый подключится, и работают по
/// очереди.
#[test]
fn everyone_who_comes_at_once_shares_one_login() {
    let stand = Stand::new();
    let busy = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let connect = || {
                    thread::sleep(Duration::from_millis(60));
                    stand.world.connect()
                };
                stand
                    .pool
                    .run(SCREENS, &Cancellation::default(), connect, |_| {
                        assert_eq!(busy.fetch_add(1, Ordering::SeqCst), 0);
                        thread::sleep(Duration::from_millis(5));
                        busy.fetch_sub(1, Ordering::SeqCst);
                        Ok(())
                    })
                    .unwrap();
            });
        }
    });
    assert_eq!(stand.world.calls(), 1);
}

/// Отказ во входе — один на всех, кто его ждал.
#[test]
fn a_refused_login_is_told_to_everyone_who_waited() {
    let stand = Stand::new();
    let (began, begun) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let first = scope.spawn(|| {
            let connect = move || {
                began.send(()).unwrap();
                finished.recv().unwrap();
                Err::<Fake, _>(rejected())
            };
            stand
                .pool
                .run(SCREENS, &Cancellation::default(), connect, |_| Ok(()))
        });
        begun.recv().unwrap();
        let others = [0; 3].map(|_| scope.spawn(|| stand.run(SCREENS, |_| Ok(()))));
        thread::sleep(Duration::from_millis(100));
        finish.send(()).unwrap();
        assert_eq!(first.join().unwrap(), Err(rejected()));
        for other in others {
            assert_eq!(other.join().unwrap(), Err(rejected()));
        }
    });
    assert_eq!(stand.world.calls(), 0);
}

/// Кто отменил своё подключение, не решает за остальных: подключается следующий.
#[test]
fn a_cancelled_login_is_taken_over_by_the_next() {
    the_next_takes_over(AppError::CANCELLED);
}

/// Чтение без человека отказалось подключаться, а экрану того же сервера человек
/// ответит: отказ его не касается.
#[test]
fn a_reading_without_a_person_does_not_refuse_for_a_screen() {
    the_next_takes_over(AppError::NEEDS_PERSON);
}

/// Первый не подключился с этой ошибкой, а тот, кто его ждал, подключается сам.
fn the_next_takes_over(answer: AppError) {
    let stand = Stand::new();
    let expected = answer.clone();
    let (began, begun) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let first = scope.spawn(|| {
            let connect = move || {
                began.send(()).unwrap();
                finished.recv().unwrap();
                Err::<Fake, _>(answer.clone())
            };
            stand
                .pool
                .run(SCREENS, &Cancellation::default(), connect, |_| Ok(()))
        });
        begun.recv().unwrap();
        let next = scope.spawn(|| stand.id(SCREENS));
        thread::sleep(Duration::from_millis(50));
        finish.send(()).unwrap();
        assert_eq!(first.join().unwrap(), Err(expected));
        assert_eq!(next.join().unwrap(), 1);
    });
}

/// Занятое соединение: `inside` выполняется, пока на нём работает другой.
fn while_busy(stand: &Stand, inside: impl FnOnce()) {
    let (began, begun) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    thread::scope(|scope| {
        scope.spawn(|| {
            let worked = stand.run(SCREENS, move |client| {
                began.send(()).unwrap();
                finished.recv().unwrap();
                Ok(client.id)
            });
            assert_eq!(worked, Ok(1));
        });
        begun.recv().unwrap();
        inside();
        finish.send(()).unwrap();
    });
}

/// Ожидание соединения можно отменить, и соединению это не вредит. Отмена во время
/// проверки его тоже не закрывает.
#[test]
fn a_cancelled_wait_leaves_the_connection_alone() {
    let stand = Stand::new();
    let cancelled = Cancellation::default();
    cancelled.request();
    while_busy(&stand, || {
        let waiting = Cancellation::default();
        let asked = waiting.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            asked.request();
        });
        let connect = || stand.world.connect();
        let answer = stand.pool.run(SCREENS, &waiting, connect, |_| Ok(()));
        assert_eq!(answer, Err(AppError::CANCELLED));
        assert!(stand.pool.is_open(SCREENS));
    });
    let mut lease = stand
        .pool
        .lease_open(SCREENS, &Cancellation::default())
        .unwrap()
        .unwrap();
    assert_eq!(lease.client().answers(&cancelled), Err(AppError::CANCELLED));
    drop(lease);
    assert_eq!(stand.id(SCREENS), 1);
    assert!(stand.world.closed().is_empty());
}

/// Отключение закрывает свободные соединения сервера сразу, и только его.
#[test]
fn disconnecting_closes_what_is_free() {
    let stand = Stand::new();
    let work = Place {
        purpose: ConnectionUse::LongWork,
        ..SCREENS
    };
    let other = Place {
        server_id: "db",
        ..SCREENS
    };
    for place in [SCREENS, work, other] {
        stand.id(place);
    }
    stand.pool.disconnect("web");
    let mut closed = stand.world.closed();
    closed.sort_unstable();
    assert_eq!(closed, [1, 2]);
    assert!(!stand.pool.is_open(SCREENS) && stand.pool.is_open(other));
    assert_eq!(stand.id(SCREENS), 4);
}

/// Занятое соединение отключение не рвёт: работа доходит до конца, и только потом
/// оно закрывается. Новая работа после отключения получает новое соединение.
#[test]
fn disconnecting_lets_the_work_finish() {
    let stand = Stand::new();
    while_busy(&stand, || {
        stand.pool.disconnect("web");
        assert!(stand.world.closed().is_empty());
        assert!(!stand.pool.is_open(SCREENS));
        assert_eq!(stand.id(SCREENS), 2);
    });
    eventually(|| stand.world.closed() == [1]);
    assert_eq!(stand.id(SCREENS), 2);
}

/// Работа, пришедшая к свободному месту до отключения, после него не подключается
/// заново: пользователь сервер уже отключил.
#[test]
fn a_late_work_does_not_bring_the_connection_back() {
    let stand = Stand::new();
    stand.id(SCREENS);
    let slot = stand.pool.slot(SCREENS);
    stand.pool.disconnect("web");
    let answer = slot.take(&Cancellation::default());
    assert!(matches!(answer, Err(AppError::Message { .. })));
    assert_eq!(stand.world.calls(), 1);
}

/// Работа, которая ждала занятого соединения в минуту отключения, не выполняется и
/// не подключается заново, даже если соединение при этом сломалось.
#[test]
fn those_who_waited_learn_about_the_disconnection() {
    for is_down in [false, true] {
        let stand = Stand::new();
        thread::scope(|scope| {
            let mut waiting = None;
            while_busy(&stand, || {
                waiting = Some(scope.spawn(|| stand.run(SCREENS, |client| Ok(client.id))));
                thread::sleep(Duration::from_millis(100));
                stand.world.is_down.store(is_down, Ordering::SeqCst);
                stand.pool.disconnect("web");
            });
            let answer = waiting.unwrap().join().unwrap();
            assert!(
                matches!(answer, Err(AppError::Message { .. })),
                "{answer:?}"
            );
        });
        assert_eq!((stand.world.calls(), stand.world.closed()), (1, vec![1]));
    }
}

/// Подключение, во время которого сервер отключили, закрывается, и работа на нём не
/// начинается. Второй попытки нет.
#[test]
fn a_connection_opened_during_the_disconnection_is_not_used() {
    let stand = Stand::new();
    let connect = || {
        stand.pool.disconnect("web");
        stand.world.connect()
    };
    let used = stand
        .pool
        .run(SCREENS, &Cancellation::default(), connect, |client| {
            Ok(client.id)
        });
    assert!(matches!(used, Err(AppError::Message { .. })), "{used:?}");
    assert_eq!(stand.world.closed(), [1]);
    assert!(!stand.pool.is_open(SCREENS));

    let stand = Stand::new();
    let lost = || {
        stand.pool.disconnect("web");
        stand.world.call();
        Err(AppError::from("the network is gone"))
    };
    let used = stand
        .pool
        .run(SCREENS, &Cancellation::default(), lost, |_| Ok(()));
    assert!(used.is_err());
    assert_eq!(stand.world.calls(), 1);
}

/// Визит берёт только то, что уже открыто, и сам ничего не открывает.
#[test]
fn a_visit_takes_only_an_open_connection() {
    let stand = Stand::new();
    let any = Cancellation::default();
    assert!(stand.pool.lease_open(SCREENS, &any).unwrap().is_none());
    stand.id(SCREENS);
    let mut lease = stand.pool.lease_open(SCREENS, &any).unwrap().unwrap();
    assert_eq!(lease.client().id, 1);
    lease.discard();
    assert!(!stand.pool.is_open(SCREENS));
    assert_eq!(stand.world.calls(), 1);
    any.request();
    stand.id(SCREENS);
    let cancelled = stand.pool.lease_open(SCREENS, &any).err();
    assert_eq!(cancelled, Some(AppError::CANCELLED));
}

/// Отмена скрывает результат операции, пока та не начала замену на
/// сервере; после этого вызывающий получает настоящий исход.
#[test]
fn a_cancelled_operation_reports_cancellation_unless_it_started_the_swap() {
    let (cancelled, running) = (Cancellation::default(), Cancellation::default());
    cancelled.request();
    assert_eq!(
        settle(Ok("saved"), false, &cancelled),
        Err(AppError::CANCELLED)
    );
    assert_eq!(settle(Ok("saved"), true, &cancelled), Ok("saved"));
    assert_eq!(
        settle::<&str>(Err("disk full".into()), true, &cancelled),
        Err(AppError::from("disk full"))
    );
    assert_eq!(settle(Ok("saved"), false, &running), Ok("saved"));
}

/// Отказ во входе и негодный ключ сразу повторно не пробуются.
#[test]
fn a_rejected_login_is_not_tried_again() {
    let profile = crate::ssh::failure::tests::failing_profile("web");
    let error = |step| AppError::from(ConnectionFailure::new(step, &profile, "x"));
    assert!(!is_worth_another_try(&error(
        ConnectionStep::Authentication
    )));
    assert!(!is_worth_another_try(&error(ConnectionStep::PrivateKey)));
    assert!(is_worth_another_try(&error(ConnectionStep::Refused)));
    assert!(is_worth_another_try(&error(ConnectionStep::Handshake)));
    assert!(!is_worth_another_try(&error(ConnectionStep::NoSecret)));
    for step in [
        ConnectionStep::AgentUnavailable,
        ConnectionStep::AgentKeyMissing,
        ConnectionStep::AgentRefused,
        ConnectionStep::AgentSilent,
    ] {
        assert!(!is_worth_another_try(&error(step)), "{step:?}");
    }
    assert!(is_worth_another_try(&"Could not reach web: reset".into()));
    // Вопрос пользователю и отозванный ключ повтор не исправит.
    for decided in [
        AppError::unknown_key_of("web"),
        AppError::changed_key_of("web"),
        AppError::VAULT_LOCKED,
        AppError::NEEDS_PERSON,
        AppError::from(format!("The host key of web {REVOKED}")),
    ] {
        assert!(!is_worth_another_try(&decided), "{decided}");
    }
}
