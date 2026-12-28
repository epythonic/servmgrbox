//! Операции интерфейса: их номера и отмена.
//!
//! Номер операции придумывает интерфейс. Отмена может прийти раньше самой
//! операции: команды выполняются в разных потоках. Такая отмена ждёт свою
//! операцию недолго, и число ожидающих ограничено.

use crate::AppError;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// Сколько отмена ждёт операцию, которая ещё не началась.
const EARLY_LIMIT: Duration = Duration::from_secs(60);
/// Сколько отмен могут ждать сразу.
const EARLY_COUNT: usize = 1024;
/// Насколько должны разойтись часы, чтобы считать, что компьютер спал.
const SLEEP_NOTICED: Duration = Duration::from_secs(30);

/// Просьба прекратить работу. Копии говорят об одной и той же просьбе. Созданную
/// через `default` никто не отменит, пока её не отдали тому, кто отменяет.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    /// Просит прекратить; отозвать просьбу нельзя.
    pub(crate) fn request(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Попросили ли прекратить.
    pub(crate) fn is_requested(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Ошибка «отменено», если попросили прекратить.
    pub(crate) fn check(&self) -> Result<(), AppError> {
        if self.is_requested() {
            return Err(AppError::CANCELLED);
        }
        Ok(())
    }

    /// Об одной ли просьбе говорят оба значения.
    fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Время по двум часам: настенные идут и во сне компьютера, вторые тогда стоят.
#[derive(Clone, Copy)]
struct Moment {
    wall: SystemTime,
    awake: Instant,
}

impl Moment {
    /// Сейчас.
    fn now() -> Self {
        Self {
            wall: SystemTime::now(),
            awake: Instant::now(),
        }
    }

    /// Сколько компьютер проспал между этим временем и `later`. Настенные часы,
    /// переведённые назад, — это не сон.
    fn slept_until(self, later: Self) -> Duration {
        let passed = later.wall.duration_since(self.wall).unwrap_or_default();
        passed.saturating_sub(later.awake.saturating_duration_since(self.awake))
    }
}

/// Что известно об операции.
enum Stage {
    /// Пришла только её отмена.
    Early(Instant),
    /// Идёт с этого времени.
    Running(Moment),
}

/// Операция на учёте.
struct Entry {
    cancellation: Cancellation,
    stage: Stage,
}

/// Учёт операций по номерам.
#[derive(Default)]
struct Registry(HashMap<String, Entry>);

impl Registry {
    /// Отменяет операцию: идущую — сразу, а ту, что ещё не началась, — при начале.
    fn cancel(&mut self, id: &str, now: Instant) {
        let entry = self.0.entry(id.to_string()).or_insert_with(|| Entry {
            cancellation: Cancellation::default(),
            stage: Stage::Early(now),
        });
        entry.cancellation.request();
        self.forget_stale(now);
    }

    /// Ставит операцию на учёт. Отменённая заранее получает свою отмену сразу.
    fn begin(&mut self, id: &str, now: Moment) -> Cancellation {
        let entry = self.0.entry(id.to_string()).or_insert_with(|| Entry {
            cancellation: Cancellation::default(),
            stage: Stage::Running(now),
        });
        entry.stage = Stage::Running(now);
        entry.cancellation.clone()
    }

    /// Снимает операцию с учёта, если под её номером не числится уже другая.
    fn finish(&mut self, id: &str, cancellation: &Cancellation) {
        if self
            .0
            .get(id)
            .is_some_and(|entry| entry.cancellation.is_same(cancellation))
        {
            self.0.remove(id);
        }
    }

    /// Идёт ли операция, начатая не позже `moment` и не пережившая сон.
    fn is_running_since(&self, moment: SystemTime, now: Moment) -> bool {
        self.0.values().any(|entry| match entry.stage {
            Stage::Early(_) => false,
            Stage::Running(began) => began.wall <= moment && began.slept_until(now) < SLEEP_NOTICED,
        })
    }

    /// Забывает отмены, которые своей операции не дождались, а сверх предела — и
    /// самые давние из остальных. Идущих операций не касается.
    fn forget_stale(&mut self, now: Instant) {
        self.0.retain(|_, entry| match entry.stage {
            Stage::Early(came) => now.saturating_duration_since(came) < EARLY_LIMIT,
            Stage::Running(_) => true,
        });
        let mut waiting: Vec<(Instant, String)> = self
            .0
            .iter()
            .filter_map(|(id, entry)| match entry.stage {
                Stage::Early(came) => Some((came, id.clone())),
                Stage::Running(_) => None,
            })
            .collect();
        let extra = waiting.len().saturating_sub(EARLY_COUNT);
        if extra > 0 {
            waiting.sort_unstable();
            for (_, id) in &waiting[..extra] {
                self.0.remove(id);
            }
        }
    }
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Mutex::default);

/// Учёт под замком. Паника под ним ничего не портит: каждая запись самостоятельна.
fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Идущая операция. С учёта снимается вместе со значением, даже если её оборвала
/// паника: иначе она считалась бы идущей и не давала бы запереться хранилищу
/// паролей.
pub(crate) struct Operation {
    /// Номер; без него операцию нельзя отменить и на учёте её нет.
    id: Option<String>,
    cancellation: Cancellation,
}

impl Operation {
    /// Начинает операцию с номером интерфейса.
    pub(crate) fn begin(id: Option<&str>) -> Self {
        Self {
            id: id.map(str::to_string),
            cancellation: id
                .map(|id| registry().begin(id, Moment::now()))
                .unwrap_or_default(),
        }
    }

    /// Просьба её прекратить.
    pub(crate) fn cancellation(&self) -> &Cancellation {
        &self.cancellation
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        if let Some(id) = &self.id {
            registry().finish(id, &self.cancellation);
        }
    }
}

/// Отменяет операцию интерфейса, в том числе ещё не начатую.
pub(crate) fn cancel_operation(id: &str) {
    registry().cancel(id, Instant::now());
}

/// Идёт ли операция, начатая не позже `moment`. Пережившая сон компьютера не
/// считается: её соединение, скорее всего, потеряно, и ради неё нельзя держать
/// хранилище паролей открытым.
pub(crate) fn operation_running_since(moment: SystemTime) -> bool {
    registry().is_running_since(moment, Moment::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    /// Отмена, пришедшая раньше операции, её находит, а вторая операция под тем же
    /// номером от прежней не зависит.
    #[test]
    fn a_cancellation_finds_an_operation_that_begins_later() {
        let mut registry = Registry::default();
        let now = Moment::now();
        registry.cancel("a", now.awake);
        assert!(!registry.is_running_since(now.wall, now));
        let first = registry.begin("a", now);
        assert!(first.is_requested());
        registry.finish("a", &first);
        let second = registry.begin("a", now);
        assert_eq!(second.check(), Ok(()));
        // Запоздалый конец первой вторую с учёта не снимает.
        registry.finish("a", &first);
        assert!(registry.is_running_since(now.wall, now));
        registry.cancel("a", now.awake);
        assert_eq!(second.check(), Err(AppError::CANCELLED));
        assert!(!registry.begin("b", now).is_requested());
    }

    /// Отмены ждут не дольше срока и не больше предела; первыми забываются самые
    /// давние, а идущих операций это не касается.
    #[test]
    fn early_cancellations_expire_and_are_limited() {
        let mut registry = Registry::default();
        let start = Moment::now();
        let after = |seconds: u64| start.awake + Duration::from_secs(seconds);
        registry.begin("running", start);
        registry.cancel("old", after(0));
        registry.cancel("fresh", after(11));
        registry.cancel("late", after(61));
        assert!(!registry.0.contains_key("old") && registry.0.contains_key("fresh"));
        for number in 0..EARLY_COUNT {
            registry.cancel(&format!("n{number}"), after(62));
        }
        assert_eq!(registry.0.len(), EARLY_COUNT + 1);
        assert!(!registry.0.contains_key("fresh") && !registry.0.contains_key("late"));
        assert!(registry.0.contains_key("running"));
    }

    /// Хранилище паролей удерживает только работа, начатая до срока и не
    /// пережившая сон компьютера: во сне настенные часы идут, а вторые стоят.
    #[test]
    fn work_that_slept_does_not_hold_the_vault() {
        let mut registry = Registry::default();
        let began = Moment::now();
        registry.begin("a", began);
        let after = |awake: Duration, slept: Duration| Moment {
            wall: began.wall + awake + slept,
            awake: began.awake + awake,
        };
        let now = after(MINUTE * 10, Duration::ZERO);
        assert!(registry.is_running_since(began.wall, now));
        assert!(!registry.is_running_since(began.wall - MINUTE, now));
        let slept = after(MINUTE * 10, MINUTE * 90);
        assert!(!registry.is_running_since(began.wall, slept));
        // Часы перевели назад: это не сон.
        let back = Moment {
            wall: began.wall - MINUTE,
            ..now
        };
        assert!(registry.is_running_since(began.wall, back));
    }

    /// Операция видна, пока идёт, и снимается с учёта даже после паники.
    #[test]
    fn a_running_operation_is_seen_until_it_ends() {
        let id = uuid::Uuid::new_v4().to_string();
        cancel_operation(&id);
        let operation = Operation::begin(Some(&id));
        assert!(operation.cancellation().is_requested());
        assert!(operation_running_since(SystemTime::now()));
        drop(operation);
        assert!(!registry().0.contains_key(&id));
        let crashed = std::panic::catch_unwind(|| {
            let _operation = Operation::begin(Some(&id));
            panic!("a crash inside an operation");
        });
        assert!(crashed.is_err() && !registry().0.contains_key(&id));
        // Операцию без номера отменить нечем, и на учёт она не встаёт.
        assert_eq!(Operation::begin(None).cancellation().check(), Ok(()));
    }
}
