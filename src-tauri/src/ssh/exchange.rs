//! Передача данных в обе стороны между каналом SSH и соединением на этом
//! компьютере. Общая для туннелей и прохода через промежуточный сервер.
//!
//! Ни чтение, ни запись не ждут, а направления независимы: сторона, которая
//! закончила отправку, всё равно получает ответ целиком.

use crate::AppError;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

/// Сколько непереданных данных копить в одну сторону.
const BUFFER_LIMIT: usize = 256 * 1024;
/// Сколько читать за раз.
const CHUNK: usize = 32 * 1024;
/// Соединение, которое столько молчит, опрашивается реже.
const IDLE_AFTER: Duration = Duration::from_secs(1);
/// Как часто опрашивать соединение, по которому недавно шли данные.
const BUSY_PAUSE: Duration = Duration::from_millis(4);
/// Как часто опрашивать молчащее соединение.
const IDLE_PAUSE: Duration = Duration::from_millis(20);
/// Код libssh2 «операция ещё не завершена» у сессии, которая не ждёт.
pub(crate) const SSH_WOULD_BLOCK: ssh2::ErrorCode = ssh2::ErrorCode::Session(-37);

/// Операция не удалась только потому, что данных или места пока нет.
pub(crate) fn is_not_ready(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

/// Сторона за сервером: канал SSH.
pub(crate) trait FarSide: Read + Write {
    /// Закончила ли она отправку; пока есть что прочитать — нет.
    fn is_over(&self) -> bool;
    /// Сообщает ей, что данных больше не будет. `false` — пока не получилось.
    fn end(&mut self) -> io::Result<bool>;
}

impl FarSide for ssh2::Channel {
    fn is_over(&self) -> bool {
        self.eof()
    }

    fn end(&mut self) -> io::Result<bool> {
        match self.send_eof() {
            Ok(()) => Ok(true),
            Err(error) if error.code() == SSH_WOULD_BLOCK => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

/// Сторона на этом компьютере.
pub(crate) trait NearSide: Read + Write {
    /// Сообщает ей, что данных больше не будет.
    fn end(&mut self);
}

impl NearSide for TcpStream {
    fn end(&mut self) {
        // Она могла уже закрыть соединение: сообщать тогда некому.
        let _ = self.shutdown(Shutdown::Write);
    }
}

/// Одно направление передачи.
#[derive(Default)]
pub(crate) struct Flow {
    /// Прочитано, но ещё не отдано.
    buffer: Vec<u8>,
    /// Последняя отправка не прошла: получатель пока не готов.
    pub(crate) blocked: bool,
    /// Источник закончил отправку.
    source_done: bool,
    /// Получателю передано всё, включая конец данных.
    finished: bool,
}

impl Flow {
    /// Можно ли читать ещё.
    fn wants_more(&self) -> bool {
        !self.source_done && self.buffer.len() < BUFFER_LIMIT
    }

    /// Всё отдано, осталось сообщить получателю о конце.
    fn is_drained(&self) -> bool {
        self.source_done && self.buffer.is_empty() && !self.finished
    }

    /// Отдаёт накопленное; возвращает, сколько байт ушло.
    pub(crate) fn drain_into(&mut self, target: &mut impl Write) -> io::Result<usize> {
        if self.buffer.is_empty() {
            return Ok(0);
        }
        match target.write(&self.buffer) {
            // libssh2 отвечает нулём и тогда, когда получатель пока не готов принять.
            Ok(0) => {
                self.blocked = true;
                Ok(0)
            }
            Ok(size) => {
                self.buffer.drain(..size);
                self.blocked = false;
                Ok(size)
            }
            Err(error) if is_not_ready(&error) => {
                self.blocked = true;
                Ok(0)
            }
            Err(error) => Err(error),
        }
    }
}

/// Сколько байтов передано за один шаг обмена.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Moved {
    /// Отправлено за сервер.
    pub sent: usize,
    /// Получено из-за сервера.
    pub received: usize,
}

/// Обмен между двумя сторонами.
pub(crate) struct Exchange {
    /// Отсюда за сервер.
    outgoing: Flow,
    /// Из-за сервера сюда.
    incoming: Flow,
    chunk: Vec<u8>,
    /// Сдвинулось ли что-нибудь на последнем шаге.
    is_moving: bool,
    /// Когда что-нибудь сдвинулось в последний раз.
    moved_at: Instant,
}

impl Exchange {
    /// Обмен, который ещё не начался.
    pub(crate) fn new() -> Self {
        Self {
            outgoing: Flow::default(),
            incoming: Flow::default(),
            chunk: vec![0; CHUNK],
            is_moving: false,
            moved_at: Instant::now(),
        }
    }

    /// Передаёт то, что можно передать сейчас. Ошибка — одна из сторон оборвалась.
    pub(crate) fn step(
        &mut self,
        far: &mut impl FarSide,
        near: &mut impl NearSide,
    ) -> Result<Moved, AppError> {
        let failed = |action: &str| {
            let message = format!("Forwarding stopped: {action}");
            move |error: io::Error| AppError::from(format!("{message}: {error}"))
        };
        let mut moved = Moved::default();
        self.is_moving = false;
        if self.outgoing.wants_more() {
            match near.read(&mut self.chunk) {
                Ok(size) => {
                    self.outgoing.source_done = size == 0;
                    self.outgoing.buffer.extend_from_slice(&self.chunk[..size]);
                    self.is_moving = true;
                }
                Err(error) if is_not_ready(&error) => {}
                Err(error) => return Err(failed("the local side was not read")(error)),
            }
        }
        moved.sent = self
            .outgoing
            .drain_into(far)
            .map_err(failed("nothing goes to the server"))?;
        if self.outgoing.is_drained() {
            self.outgoing.finished = far
                .end()
                .map_err(failed("the server was not told about the end"))?;
        }
        if self.incoming.wants_more() {
            match far.read(&mut self.chunk) {
                // Ноль байт бывает и без конца данных, поэтому решает `is_over`.
                Ok(0) => self.incoming.source_done = far.is_over(),
                Ok(size) => {
                    moved.received = size;
                    self.incoming.buffer.extend_from_slice(&self.chunk[..size]);
                }
                Err(error) if is_not_ready(&error) => {}
                Err(error) => return Err(failed("the server was not read")(error)),
            }
        }
        let delivered = self
            .incoming
            .drain_into(near)
            .map_err(failed("nothing goes to the local side"))?;
        if self.incoming.is_drained() {
            near.end();
            self.incoming.finished = true;
        }
        self.is_moving |= moved != Moved::default() || delivered > 0;
        if self.is_moving {
            self.moved_at = Instant::now();
        }
        Ok(moved)
    }

    /// Закончила ли отправку сторона на этом компьютере.
    pub(crate) fn near_is_done(&self) -> bool {
        self.outgoing.source_done
    }

    /// Отдано ли сюда всё, что было за сервером, вместе с концом данных.
    pub(crate) fn far_is_delivered(&self) -> bool {
        self.incoming.finished
    }

    /// Закончены ли оба направления.
    pub(crate) fn is_finished(&self) -> bool {
        self.outgoing.finished && self.incoming.finished
    }

    /// Сколько времени ничего не передаётся.
    pub(crate) fn quiet_for(&self) -> Duration {
        self.moved_at.elapsed()
    }

    /// Отдыхает, если на последнем шаге ничего не сдвинулось: недолго, пока данные
    /// шли недавно, и дольше, когда соединение молчит.
    pub(crate) fn rest(&self) {
        if self.is_moving {
            return;
        }
        thread::sleep(if self.quiet_for() < IDLE_AFTER {
            BUSY_PAUSE
        } else {
            IDLE_PAUSE
        });
    }

    /// То, что не успело уйти за сервер.
    pub(crate) fn into_outgoing(self) -> Flow {
        self.outgoing
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Сторона обмена, которая отдаёт и принимает понемногу и не каждый раз.
    pub(in crate::ssh) struct Slow {
        /// Что она отправит.
        pub gives: Vec<u8>,
        /// Что до неё дошло.
        pub got: Vec<u8>,
        /// Сколько байтов проходит за раз.
        pub step: usize,
        /// Каждая какая по счёту попытка удаётся.
        pub every: usize,
        /// Закроет ли она отправку, когда всё отдаст.
        pub ends: bool,
        /// Сообщили ли ей о конце данных.
        pub told: bool,
        tries: usize,
    }

    impl Slow {
        /// Сторона, которая отправит эти данные и закроет отправку.
        pub(in crate::ssh) fn new(gives: Vec<u8>, step: usize, every: usize) -> Self {
            Self {
                gives,
                got: Vec::new(),
                step,
                every,
                ends: true,
                told: false,
                tries: 0,
            }
        }

        /// Готова ли она в этот раз.
        fn is_ready(&mut self) -> io::Result<()> {
            self.tries += 1;
            if self.tries.is_multiple_of(self.every) {
                Ok(())
            } else {
                Err(ErrorKind::WouldBlock.into())
            }
        }
    }

    impl Read for Slow {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.gives.is_empty() && !self.ends {
                return Err(ErrorKind::WouldBlock.into());
            }
            self.is_ready()?;
            let size = self.step.min(self.gives.len()).min(buffer.len());
            buffer[..size].copy_from_slice(&self.gives[..size]);
            self.gives.drain(..size);
            Ok(size)
        }
    }

    impl Write for Slow {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            assert!(!self.told, "data after the end");
            self.is_ready()?;
            let size = self.step.min(bytes.len());
            self.got.extend_from_slice(&bytes[..size]);
            Ok(size)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl FarSide for Slow {
        fn is_over(&self) -> bool {
            self.ends && self.gives.is_empty()
        }

        fn end(&mut self) -> io::Result<bool> {
            self.told = self.is_ready().is_ok();
            Ok(self.told)
        }
    }

    impl NearSide for Slow {
        fn end(&mut self) {
            self.told = true;
        }
    }

    /// Байты, в которых заметны и потеря, и перестановка.
    pub(in crate::ssh) fn data(size: usize) -> Vec<u8> {
        (0..size).map(|index| (index / 251 + index) as u8).collect()
    }

    /// Доводит обмен до конца; возвращает стороны и самый большой запас данных.
    fn run(mut far: Slow, mut near: Slow) -> (Slow, Slow, usize) {
        let mut exchange = Exchange::new();
        let mut held = 0;
        while !exchange.is_finished() {
            exchange.step(&mut far, &mut near).unwrap();
            let flows = [&exchange.outgoing, &exchange.incoming];
            held = held.max(
                flows
                    .map(|flow| flow.buffer.len())
                    .into_iter()
                    .max()
                    .unwrap(),
            );
        }
        (far, near, held)
    }

    /// Медленная сторона не теряет данных и не заставляет копить их без предела, а
    /// вторая сторона в это время получает своё.
    #[test]
    fn a_slow_side_loses_nothing_and_holds_the_other_back() {
        let (there, back) = (data(3 * BUFFER_LIMIT), data(2 * BUFFER_LIMIT + 7));
        for (slow_far, slow_near) in [(true, false), (false, true), (true, true)] {
            let pace = |is_slow| if is_slow { (700, 3) } else { (CHUNK, 1) };
            let (far, near) = (pace(slow_far), pace(slow_near));
            let (far, near, held) = run(
                Slow::new(back.clone(), far.0, far.1),
                Slow::new(there.clone(), near.0, near.1),
            );
            assert!(far.got == there && near.got == back);
            assert!(far.told && near.told);
            assert!(held < BUFFER_LIMIT + CHUNK, "{held}");
        }
    }

    /// Сторона, которая закончила отправку, получает ответ целиком.
    #[test]
    fn an_early_end_does_not_cut_the_answer() {
        let (far, near, _) = run(
            Slow::new(data(100_000), 900, 2),
            Slow::new(b"ask".to_vec(), CHUNK, 1),
        );
        assert_eq!(far.got, b"ask");
        assert!(near.got == data(100_000));
    }

    /// Сторона, которая пока ничего не принимает, обмена не обрывает и данных не
    /// теряет, а ждут её с отдыхом, а не крутясь впустую.
    #[test]
    fn a_side_that_takes_nothing_yet_is_waited_for() {
        let mut exchange = Exchange::new();
        let mut near = Slow::new(b"data".to_vec(), CHUNK, 1);
        near.ends = false;
        let mut far = Slow::new(Vec::new(), 0, 1);
        far.ends = false;
        for _ in 0..3 {
            let moved = exchange.step(&mut far, &mut near).unwrap();
            assert_eq!(moved, Moved::default());
        }
        assert!(!exchange.is_moving && exchange.outgoing.blocked);
        far.step = CHUNK;
        assert_eq!(exchange.step(&mut far, &mut near).unwrap().sent, 4);
        assert_eq!(far.got, b"data");
    }
}
