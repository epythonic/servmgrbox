//! Отсчёт времени для проверки серверов, пока окна приложения не видно.
//!
//! В окне, которого не видно, таймеры страницы замирают, а события бэкенда до
//! неё доходят. Поэтому время отсчитывает поток здесь, а что и когда читать,
//! по-прежнему решает интерфейс: толчок означает только «проверь, не пора ли».

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

/// Промежуток между толчками. Он же — самый короткий срок повторного чтения.
const PERIOD: Duration = Duration::from_secs(15);

/// Отсчёт приложения. Копии ведут к одному и тому же; толчки идут, только пока
/// о них просят.
#[derive(Clone, Default)]
pub(crate) struct WatchPulse {
    /// Пока отправитель жив, поток отсчёта работает.
    running: Arc<Mutex<Option<Sender<()>>>>,
}

impl WatchPulse {
    /// Начинает отсчёт заново: прежний, если он шёл, заканчивается. `beat`
    /// вызывается из потока отсчёта.
    pub(crate) fn start(&self, beat: impl Fn() + Send + 'static) {
        self.start_every(PERIOD, beat);
    }

    /// То же с произвольным промежутком: тест не может ждать настоящий.
    fn start_every(&self, period: Duration, beat: impl Fn() + Send + 'static) {
        let (sender, stopped) = mpsc::channel::<()>();
        self.replace(Some(sender));
        thread::spawn(move || {
            while stopped.recv_timeout(period) == Err(RecvTimeoutError::Timeout) {
                beat();
            }
        });
    }

    /// Заканчивает отсчёт. Толчок, который уже начался, доходит.
    pub(crate) fn stop(&self) {
        self.replace(None);
    }

    /// Меняет отправителя; прежний исчезает, и его поток заканчивается сам.
    fn replace(&self, next: Option<Sender<()>>) {
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    const SHORT: Duration = Duration::from_millis(5);
    /// Сколько ждать того, что должно случиться.
    const PATIENCE: Duration = Duration::from_secs(10);

    /// Начинает отсчёт, толчки которого приходят в канал. Канал закрывается
    /// вместе с потоком отсчёта.
    fn beats(pulse: &WatchPulse) -> Receiver<()> {
        let (sender, beats) = mpsc::channel();
        pulse.start_every(SHORT, move || {
            let _ = sender.send(());
        });
        beats
    }

    /// Дочитывает канал до конца; `false`, если отсчёт всё ещё идёт.
    fn has_ended(beats: &Receiver<()>) -> bool {
        let deadline = std::time::Instant::now() + PATIENCE;
        while std::time::Instant::now() < deadline {
            if beats.recv_timeout(PATIENCE) == Err(RecvTimeoutError::Disconnected) {
                return true;
            }
        }
        false
    }

    /// Толчки повторяются, пока их не остановят, и после остановки поток
    /// заканчивается.
    #[test]
    fn beats_until_it_is_stopped() {
        let pulse = WatchPulse::default();
        let beats = beats(&pulse);
        for _ in 0..3 {
            beats.recv_timeout(PATIENCE).unwrap();
        }
        pulse.stop();
        assert!(has_ended(&beats));
    }

    /// Перезагруженная страница просит толчки снова: двух отсчётов сразу не бывает.
    #[test]
    fn a_new_start_ends_the_previous_one() {
        let pulse = WatchPulse::default();
        let first = beats(&pulse);
        let second = beats(&pulse);
        assert!(has_ended(&first));
        second.recv_timeout(PATIENCE).unwrap();
    }

    /// Вместе с приложением заканчивается и отсчёт.
    #[test]
    fn ends_together_with_its_owner() {
        let pulse = WatchPulse::default();
        let beats = beats(&pulse);
        drop(pulse);
        assert!(has_ended(&beats));
    }
}
