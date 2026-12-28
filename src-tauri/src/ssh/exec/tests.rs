//! Проверки чтения команды без сети: пределы, молчание, отмена, слова во ввод и
//! конец потоков.

use super::*;
use std::collections::VecDeque;

/// Что происходит с командой при одном чтении обоих потоков.
enum Turn {
    /// Пришли эти части stdout и stderr.
    Says(&'static str, &'static str),
    /// Ничего не пришло.
    Silent,
    /// Команда закрыла вывод; пришедшее до этого уже прочитано.
    Ends,
    /// Связь оборвалась.
    Breaks,
}

/// Команда, которая ведёт себя по записи.
struct Recorded {
    turns: VecDeque<Turn>,
    /// Часть stderr текущего чтения.
    aside: &'static str,
    /// Что дошло до ввода.
    typed: Vec<u8>,
    /// Сколько байтов ввода помещается за раз.
    room: usize,
}

impl Recorded {
    /// Команда с такими чтениями. Когда запись кончится, она молчит.
    fn new(turns: impl IntoIterator<Item = Turn>) -> Self {
        Self {
            turns: turns.into_iter().collect(),
            aside: "",
            typed: Vec::new(),
            room: usize::MAX,
        }
    }
}

/// Кладёт часть в буфер; пустая — «сейчас ничего нет».
fn put(chunk: &str, buffer: &mut [u8]) -> io::Result<usize> {
    if chunk.is_empty() {
        return Err(ErrorKind::WouldBlock.into());
    }
    buffer[..chunk.len()].copy_from_slice(chunk.as_bytes());
    Ok(chunk.len())
}

impl Running for Recorded {
    fn output(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.turns.pop_front() {
            Some(Turn::Says(printed, said)) => {
                self.aside = said;
                put(printed, buffer)
            }
            Some(Turn::Breaks) => Err(ErrorKind::ConnectionReset.into()),
            Some(Turn::Ends) => panic!("a command that has ended is not read"),
            Some(Turn::Silent) | None => put("", buffer),
        }
    }

    fn complaint(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        put(std::mem::take(&mut self.aside), buffer)
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let size = bytes.len().min(self.room);
        self.typed.extend_from_slice(&bytes[..size]);
        Ok(size)
    }

    fn is_over(&self) -> bool {
        matches!(self.turns.front(), Some(Turn::Ends))
    }
}

/// Пределы для тестов: молчание терпят недолго.
fn limits(output: usize) -> Limits {
    Limits {
        output,
        silence: Duration::from_millis(200),
        cancellable: true,
    }
}

/// Читает команду до конца с этим пределом.
fn read(turns: impl IntoIterator<Item = Turn>, limit: usize) -> Result<RawOutput, AppError> {
    let mut reading = Reading::new(limits(limit), Cancellation::default());
    follow(&mut Recorded::new(turns), |printed, said| {
        reading.take(printed, said)
    })?;
    reading.finish()
}

/// Потоки собираются каждый в своём порядке, и конец одного из них второму не
/// мешает.
#[test]
fn both_streams_are_collected_to_the_end() {
    let output = read(
        [
            Turn::Says("one ", "bad "),
            Turn::Silent,
            Turn::Says("two", ""),
            Turn::Says("", "news"),
            Turn::Ends,
        ],
        100,
    )
    .unwrap();
    assert_eq!(output.stdout, b"one two");
    assert_eq!(output.stderr, b"bad news");
    assert!(!output.truncated);
}

/// Предел у каждого потока свой. Ровно по пределу — ещё целый вывод, а лишнее
/// читается дальше и отбрасывается с отметкой.
#[test]
fn what_does_not_fit_is_dropped_and_marked() {
    let exact = read([Turn::Says("12345", "123"), Turn::Ends], 5).unwrap();
    assert_eq!((exact.stdout.len(), exact.truncated), (5, false));

    for over in [("1234", "123"), ("123", "1234")] {
        let turns = [
            Turn::Says("ab", "cd"),
            Turn::Says(over.0, over.1),
            Turn::Says("more", "more"),
            Turn::Ends,
        ];
        let output = read(turns, 5).unwrap();
        assert_eq!((output.stdout.len(), output.stderr.len()), (5, 5));
        assert!(output.truncated);
        assert!(output.into_text().whole(5).is_err());
    }
}

/// Байты, которые не текст, не раздувают ответ сверх предела: предел считается
/// по байтам сервера, а не по знакам замены.
#[test]
fn replaced_bytes_do_not_count_against_the_limit() {
    let raw = RawOutput {
        stdout: vec![0xff; 5],
        ..RawOutput::default()
    };
    let text = raw.into_text().whole(5).unwrap();
    assert_eq!(text.stdout, "\u{fffd}".repeat(5));
}

/// Срок молчания начинается заново с каждым словом.
#[test]
fn only_silence_ends_the_waiting() {
    let mut turns = Vec::new();
    for _ in 0..3 {
        turns.push(Turn::Says("", "."));
        // Четыре отдыха — половина срока.
        turns.extend((0..4).map(|_| Turn::Silent));
    }
    turns.push(Turn::Ends);
    assert_eq!(read(turns, 100).unwrap().stderr, b"...");

    let error = read([Turn::Says("begun", "")], 100).unwrap_err();
    assert!(error.to_string().contains("without output"), "{error}");
}

/// Отмена прекращает чтение молчащей команды, не дожидаясь её срока, и важнее
/// вывода, который к этому времени пришёл.
#[test]
fn a_request_to_stop_ends_the_reading() {
    let cancellation = Cancellation::default();
    let patient = Limits {
        silence: Duration::from_secs(60),
        ..limits(100)
    };
    let mut reading = Reading::new(patient, cancellation.clone());
    let mut turns = 0;
    follow(
        &mut Recorded::new([Turn::Says("begun", "")]),
        |printed, said| {
            turns += 1;
            if turns == 3 {
                cancellation.request();
            }
            reading.take(printed, said)
        },
    )
    .unwrap();
    assert_eq!(turns, 3);
    assert_eq!(reading.finish().err(), Some(AppError::CANCELLED));
}

/// Обрыв связи — ошибка, даже если часть вывода уже пришла.
#[test]
fn a_lost_connection_is_not_an_end() {
    let error = read([Turn::Says("half", ""), Turn::Breaks], 100).unwrap_err();
    assert!(error
        .to_string()
        .starts_with("Could not read remote output"));
}

/// Слово во ввод уходит по частям, если сразу не помещается, и ровно один раз.
#[test]
fn a_word_is_sent_once_even_in_pieces() {
    let mut command = Recorded::new([]);
    command.room = 2;
    let mut turns = 0;
    follow(&mut command, |_, _| {
        turns += 1;
        match turns {
            1 => LiveStep::Send(b"stop\n"),
            5 => LiveStep::Finish,
            _ => LiveStep::Wait,
        }
    })
    .unwrap();
    assert_eq!(command.typed, b"stop\n");
}

/// Ответ команды с этим кодом.
fn answer(exit_code: i32, stdout: &str, stderr: &str) -> ExecOutput {
    ExecOutput {
        stdout: stdout.into(),
        stderr: stderr.into(),
        exit_code,
        truncated: false,
    }
}

/// Причину называет сама команда, а код — только когда она промолчала.
#[test]
fn a_failure_is_told_in_the_words_of_the_command() {
    assert_eq!(answer(0, "done\n", "note").successful().unwrap(), "done\n");
    let failure = |stdout, stderr| {
        let error = answer(127, stdout, stderr).successful().unwrap_err();
        error.to_string()
    };
    assert_eq!(failure("out", " no such file \n"), "no such file");
    assert_eq!(failure("out\n", "\n"), "out");
    assert!(failure("", "").contains("not found"));
    assert!(command_error(&answer(77, "", "")).contains("77"));
}

/// Отказ в правах узнаётся в любом из потоков и в любом регистре.
#[test]
fn a_refusal_is_recognised_in_either_stream() {
    assert!(is_permission_error(&answer(1, "", "Permission Denied")));
    assert!(is_permission_error(&answer(1, "sh: must be root", "")));
    assert!(!is_permission_error(&answer(1, "permission", "denied")));
}
