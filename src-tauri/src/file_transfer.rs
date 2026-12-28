//! Передача файлов между этим компьютером и сервером.
//!
//! Обе стороны устроены одинаково: сначала источник обходится целиком и
//! складывается в план, потом по плану идёт запись. То, чего передать нельзя,
//! названо до первой записи, а не посередине. Загрузка — в `upload.rs`,
//! скачивание — в `download.rs`, здесь общее: счёт переданного, отмена и
//! перекладывание одного файла.
//!
//! Модуль не знает о Tauri: о ходе передачи он сообщает функции `Report`.

mod download;
mod upload;

#[cfg(test)]
mod live_tests;

pub(crate) use self::download::{download_path, Destination};
pub(crate) use self::upload::upload_path;

use crate::ssh::Cancellation;
use crate::AppError;
use serde::Serialize;
use std::fmt::Display;
use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Размер части, которой файл читается и передаётся.
const CHUNK_BYTES: usize = 128 * 1024;
/// Чаще о ходе передачи не сообщается: части идут сотнями в секунду, а глазу
/// столько не нужно.
const REPORT_EVERY: Duration = Duration::from_millis(100);

/// Сколько передано и сколько всего.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TransferProgress {
    /// Идентификатор операции: по нему интерфейс находит передачу в очереди.
    pub transfer_id: String,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub completed_files: u64,
    pub total_files: u64,
}

/// Получатель сообщений о ходе передачи. Команда Tauri превращает их в событие
/// `transfer-progress`, тесты складывают в список.
pub(crate) type Report<'a> = &'a dyn Fn(&TransferProgress);

/// Одна передача: её счёт, просьба об отмене и получатель сообщений.
struct Transfer<'a> {
    progress: TransferProgress,
    report: Report<'a>,
    /// Когда сообщено о последней части; до первой части — `None`.
    reported: Option<Instant>,
    cancellation: Cancellation,
    /// Часть файла, которая сейчас в пути; одна на все файлы передачи.
    chunk: Vec<u8>,
}

impl<'a> Transfer<'a> {
    /// Новая передача; объём становится известен в `begin`. Без операции
    /// идентификатор свой. Отменить передачу можно, когда ей отдана просьба
    /// открытого соединения.
    fn new(report: Report<'a>, operation_id: Option<&str>) -> Self {
        Self {
            progress: TransferProgress {
                transfer_id: operation_id
                    .map_or_else(|| Uuid::new_v4().to_string(), str::to_string),
                completed_bytes: 0,
                total_bytes: 0,
                completed_files: 0,
                total_files: 0,
            },
            report,
            reported: None,
            cancellation: Cancellation::default(),
            chunk: vec![0; CHUNK_BYTES],
        }
    }

    /// Ошибка отмены, если пользователь остановил передачу.
    fn check(&self) -> Result<(), AppError> {
        self.cancellation.check()
    }

    /// Запоминает объём передачи и сообщает о её начале. Размеры берутся из
    /// плана: файл, который растёт, передаст больше.
    fn begin(&mut self, sizes: impl IntoIterator<Item = u64>) {
        for size in sizes {
            self.progress.total_files += 1;
            self.progress.total_bytes += size;
        }
        (self.report)(&self.progress);
    }

    /// Перекладывает всё, что отдаёт `source`, в `target` и возвращает число
    /// байт. Имена нужны только словам об ошибке. Файл ещё не считается
    /// переданным: его место занимает вызывающий, и он же зовёт `file_done`.
    fn copy(
        &mut self,
        (source, source_name): (&mut dyn Read, &dyn Display),
        (target, target_name): (&mut dyn Write, &dyn Display),
    ) -> Result<u64, AppError> {
        let mut copied = 0;
        loop {
            self.check()?;
            let length = match source.read(&mut self.chunk) {
                Ok(0) => return Ok(copied),
                Ok(length) => length,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(format!("Could not read {source_name}: {error}").into()),
            };
            target
                .write_all(&self.chunk[..length])
                .map_err(|error| format!("Could not write {target_name}: {error}"))?;
            copied += length as u64;
            self.advance(length as u64);
        }
    }

    /// Учитывает переданную часть и сообщает о ней, если подошло время.
    fn advance(&mut self, bytes: u64) {
        self.progress.completed_bytes += bytes;
        if self
            .reported
            .is_none_or(|earlier| earlier.elapsed() >= REPORT_EVERY)
        {
            self.reported = Some(Instant::now());
            (self.report)(&self.progress);
        }
    }

    /// Учитывает файл, который занял своё место.
    fn file_done(&mut self) {
        self.progress.completed_files += 1;
    }

    /// Сообщает, на чём передача закончилась: последняя часть могла прийти
    /// раньше срока и остаться без сообщения.
    fn finish(self) {
        (self.report)(&self.progress);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;
    use std::io::{self, Cursor};
    use std::path::PathBuf;

    /// Временный каталог теста; удаляется, когда тест закончился. Имя короткое:
    /// путь к сокету в нём должен уложиться в предел для `sockaddr_un`.
    pub(super) struct Scratch(PathBuf);

    impl Scratch {
        /// Создаёт новый пустой каталог.
        pub(super) fn new() -> Self {
            let id = Uuid::new_v4().simple().to_string();
            let path = std::env::temp_dir().join(format!("sbx-{}", &id[..12]));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// Путь внутри каталога; пустой — сам каталог.
        pub(super) fn join(&self, relative: &str) -> PathBuf {
            self.0.join(relative)
        }

        /// Создаёт файл вместе с каталогами на пути к нему.
        pub(super) fn file(&self, relative: &str, content: &str) -> PathBuf {
            let path = self.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Источник, который отдаёт заготовленные ответы по одному.
    struct Answers(Vec<io::Result<&'static [u8]>>);

    impl Read for Answers {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let part = self.0.remove(0)?;
            buffer[..part.len()].copy_from_slice(part);
            Ok(part.len())
        }
    }

    /// Приёмник, запись в который всегда отказывает.
    struct Full;

    impl Write for Full {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("no space"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Сообщения несут идентификатор операции: по нему интерфейс находит
    /// передачу в очереди. Без операции идентификатор свой и непустой.
    #[test]
    fn a_transfer_is_known_by_the_id_of_its_operation() {
        let id = |operation| Transfer::new(&|_| {}, operation).progress.transfer_id;
        assert_eq!(id(Some("operation-7")), "operation-7");
        assert!(!id(None).is_empty());
        assert_ne!(id(None), id(None));
    }

    /// Начало, первая часть и конец видны всегда, а сотни частей подряд
    /// отдельными сообщениями не идут.
    #[test]
    fn the_start_the_first_part_and_the_end_are_always_reported() {
        let seen = RefCell::new(Vec::new());
        let report = |progress: &TransferProgress| {
            seen.borrow_mut()
                .push((progress.completed_bytes, progress.completed_files));
        };
        let mut transfer = Transfer::new(&report, None);
        transfer.begin([1_000, 0]);
        assert_eq!(transfer.progress.total_files, 2);
        assert_eq!(transfer.progress.total_bytes, 1_000);
        let mut parts = Answers((0..1_000).map(|_| Ok(&b"x"[..])).collect());
        let mut target = Vec::new();
        let copied = transfer
            .copy((&mut parts, &"a"), (&mut target, &"b"))
            .unwrap();
        transfer.file_done();
        transfer.finish();
        assert_eq!((copied, target.len()), (1_000, 1_000));
        let seen = seen.into_inner();
        assert_eq!(seen[..2], [(0, 0), (1, 0)]);
        assert_eq!(seen.last(), Some(&(1_000, 1)));
        assert!(seen.len() < 100, "{} messages", seen.len());
    }

    /// Файл длиннее одной части перекладывается без потерь; прерванное чтение
    /// повторяется.
    #[test]
    fn a_long_file_is_copied_whole() {
        let content: Vec<u8> = (0..CHUNK_BYTES * 2 + 7).map(|at| at as u8).collect();
        let mut transfer = Transfer::new(&|_| {}, None);
        let mut target = Vec::new();
        let copied = transfer
            .copy((&mut Cursor::new(&content), &"a"), (&mut target, &"b"))
            .unwrap();
        assert_eq!(copied, content.len() as u64);
        assert!(target == content);

        let mut broken = Answers(vec![
            Ok(b"on"),
            Err(ErrorKind::Interrupted.into()),
            Ok(b"e"),
        ]);
        let mut target = Vec::new();
        assert_eq!(
            transfer.copy((&mut broken, &"a"), (&mut target, &"b")),
            Ok(3)
        );
        assert_eq!(target, b"one");
    }

    /// Ошибка называет ту сторону, на которой случилась; отмена остаётся
    /// отменой.
    #[test]
    fn a_failure_names_its_side() {
        let mut transfer = Transfer::new(&|_| {}, None);
        let mut lost = Answers(vec![Ok(b"x"), Err(io::Error::other("lost"))]);
        let error = transfer
            .copy((&mut lost, &"/srv/a"), (&mut Vec::new(), &"/tmp/a"))
            .unwrap_err();
        assert_eq!(error, "Could not read /srv/a: lost".into());
        let error = transfer
            .copy((&mut Cursor::new(b"x"), &"/srv/a"), (&mut Full, &"/tmp/a"))
            .unwrap_err();
        assert_eq!(error, "Could not write /tmp/a: no space".into());
        transfer.cancellation.request();
        assert_eq!(
            transfer.copy((&mut Cursor::new(b"x"), &"a"), (&mut Vec::new(), &"b")),
            Err(AppError::CANCELLED)
        );
    }
}
