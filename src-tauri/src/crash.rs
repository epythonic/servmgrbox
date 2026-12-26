//! Паника в потоке приложения: работа обрывается, а приложение живёт дальше.
//!
//! Ловят её там, где иначе ответа ждали бы вечно: вокруг команды
//! (`command_guard.rs`) и вокруг долгих сеансов — терминалов, журналов,
//! туннелей.

use std::panic::{catch_unwind, AssertUnwindSafe};

/// Что сказать о работе, внутри которой случилась паника.
pub(crate) const CRASHED: &str = "The app failed inside the command; what was done is unknown";

/// Выполняет работу; `None`, если внутри неё случилась паника. Её текст уже
/// записан в поток ошибок приложения.
pub(crate) fn survive<T>(work: impl FnOnce() -> T) -> Option<T> {
    // Общее состояние паника не портит: незаконченную транзакцию база
    // откатывает сама, а соединение с сервером больше не берут из кэша.
    catch_unwind(AssertUnwindSafe(work)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Паника заканчивает только свою работу.
    #[test]
    fn a_panic_ends_only_its_own_work() {
        assert_eq!(survive(|| -> u8 { panic!("a test panic") }), None);
        assert_eq!(survive(|| 1), Some(1));
    }
}
