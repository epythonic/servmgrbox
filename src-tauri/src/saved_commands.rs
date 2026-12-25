//! Сохранённые команды: проверка полей, запуск, вывод по ходу, остановка и исход.
//!
//! Команду запускает скрипт `command_run.sh`. Он держит её в своей группе
//! процессов, чтобы её было чем остановить, сливает вывод и ошибки в один поток
//! и называет исход словами с меткой запуска. Запускается команда не больше
//! одного раза: после потери связи исход неизвестен, и повтора нет.

use crate::command_failure::{CommandFailure, CommandField, CommandReason};
use crate::models::{CommandOutcome, CommandOutput, CommandRun, SavedCommandInput, ServerProfile};
use crate::script_output::new_mark;
use crate::ssh::{is_control_error, quote_shell, with_command_client, LiveStep, SshClient};
use crate::storage::Store;
use crate::sudo::{root_access, PASSWORD_MISSING, PASSWORD_REJECTED};
use crate::utf8_stream::{take_rest, take_text};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Скрипт запуска; его же проверяют сценарии в `scripts/commands/`.
const SCRIPT: &str = include_str!("scripts/command_run.sh");
/// Самое длинное имя команды, знаков.
const NAME_LIMIT: usize = 200;
/// Самый длинный текст команды, байт.
const TEXT_LIMIT: usize = 20_000;
/// Сколько последних байт вывода хранить.
const OUTPUT_LIMIT: usize = 1024 * 1024;
/// Сколько байт отправлять интерфейсу за раз: больше на экран всё равно не
/// поместится, а итоговый ответ принесёт весь хвост.
const EVENT_LIMIT: usize = 64 * 1024;
/// Как часто отправлять интерфейсу вывод.
const EVENT_INTERVAL: Duration = Duration::from_millis(100);
/// Скрипт напоминает о себе раз в 15 секунд; после трёх пропусков связь
/// считается потерянной.
const SILENCE_LIMIT: Duration = Duration::from_secs(45);
/// Сколько ждать слова скрипта после просьбы остановиться.
const STOP_PATIENCE: Duration = Duration::from_secs(20);
/// Сколько хранить того, что сервер сказал помимо команды.
const COMPLAINT_LIMIT: usize = 4 * 1024;

/// Проверяет поля формы и приводит их к виду, в котором они хранятся.
pub(crate) fn check(input: &SavedCommandInput) -> Result<SavedCommandInput, CommandFailure> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(CommandFailure::field(
            CommandReason::Empty,
            CommandField::Name,
        ));
    }
    if name.chars().count() > NAME_LIMIT {
        return Err(CommandFailure::field(
            CommandReason::TooLong,
            CommandField::Name,
        ));
    }
    Ok(SavedCommandInput {
        name: name.to_string(),
        command: check_text(&input.command)?,
        ..input.clone()
    })
}

/// Проверяет текст команды. Концы строк из чужих редакторов становятся
/// обычными: оболочка приняла бы `\r` за часть слова.
fn check_text(text: &str) -> Result<String, CommandFailure> {
    let refuse = |reason| Err(CommandFailure::field(reason, CommandField::Command));
    let text = text.replace("\r\n", "\n");
    let text = text.trim();
    if text.is_empty() {
        return refuse(CommandReason::Empty);
    }
    if text.len() > TEXT_LIMIT {
        return refuse(CommandReason::TooLong);
    }
    if text
        .chars()
        .any(|sign| sign.is_control() && !matches!(sign, '\n' | '\t'))
    {
        return refuse(CommandReason::BadText);
    }
    Ok(text.to_string())
}

/// Конец вывода: последние `OUTPUT_LIMIT` байт и число отброшенных.
#[derive(Default)]
struct Tail {
    bytes: Vec<u8>,
    dropped: usize,
}

impl Tail {
    /// Дописывает вывод. Лишнее срезается не каждый раз, а когда его накопится
    /// вдвое: иначе каждая порция сдвигала бы весь мегабайт.
    fn push(&mut self, chunk: &[u8]) {
        self.bytes.extend_from_slice(chunk);
        if self.bytes.len() > OUTPUT_LIMIT * 2 {
            self.cut();
        }
    }

    /// Оставляет последние `OUTPUT_LIMIT` байт, по возможности с начала строки.
    fn cut(&mut self) {
        let Some(extra) = self.bytes.len().checked_sub(OUTPUT_LIMIT) else {
            return;
        };
        if extra == 0 {
            return;
        }
        let line = self.bytes[extra..]
            .iter()
            .take(EVENT_LIMIT)
            .position(|byte| *byte == b'\n')
            .map_or(extra, |end| extra + end + 1);
        self.bytes.drain(..line);
        self.dropped += line;
    }

    /// Итоговый текст и число отброшенных байт.
    fn finish(mut self) -> (String, usize) {
        self.cut();
        (take_rest(&mut self.bytes), self.dropped)
    }
}

/// Разбирает ответ скрипта: отделяет вывод команды от слов с меткой.
struct Reply {
    mark: Vec<u8>,
    /// Байты, которые могут оказаться началом метки или её строки.
    held: Vec<u8>,
    /// Метка уже встретилась: дальше идут слова скрипта, а между ними может
    /// быть вывод процессов, оставшихся в фоне.
    ended: bool,
    /// Слова скрипта.
    words: Vec<String>,
    /// Скрипт начал работу.
    started: bool,
    tail: Tail,
    /// Вывод, ещё не отправленный интерфейсу.
    unsent: Vec<u8>,
    /// Сколько байт не попадёт в события: интерфейс не успевает за выводом.
    skipped: usize,
    /// stderr скрипта: метки `alive` и то, что сказал sudo или сервер.
    complaint: Vec<u8>,
}

/// Чем закончилась команда по словам скрипта.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Outcome(CommandOutcome),
    /// Команда не запускалась: на сервере нет `setsid`.
    NoSetsid,
}

impl Reply {
    /// Ответ с этой меткой ещё не начался.
    fn new(mark: &str) -> Self {
        Self {
            mark: mark.as_bytes().to_vec(),
            held: Vec::new(),
            ended: false,
            words: Vec::new(),
            started: false,
            tail: Tail::default(),
            unsent: Vec::new(),
            skipped: 0,
            complaint: Vec::new(),
        }
    }

    /// Принимает порцию stdout.
    fn output(&mut self, chunk: &[u8]) {
        self.held.extend_from_slice(chunk);
        loop {
            let size = self.mark.len();
            let found = self.held.windows(size).position(|part| part == self.mark);
            // Конец порции может быть началом метки.
            let ready = found.unwrap_or_else(|| {
                let suspicious = (1..size.min(self.held.len() + 1))
                    .rev()
                    .find(|size| self.held.ends_with(&self.mark[..*size]));
                self.held.len() - suspicious.unwrap_or(0)
            });
            let before: Vec<u8> = self.held.drain(..ready).collect();
            if !self.ended {
                self.printed(&before);
            }
            if found.is_none() {
                return;
            }
            self.ended = true;
            let Some(end) = self.held.iter().position(|byte| *byte == b'\n') else {
                return;
            };
            let line: Vec<u8> = self.held.drain(..=end).collect();
            let word = String::from_utf8_lossy(&line[size..end]);
            self.words.push(word.trim().to_string());
        }
    }

    /// Запоминает напечатанное командой.
    fn printed(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.tail.push(bytes);
        self.unsent.extend_from_slice(bytes);
        if let Some(extra) = self.unsent.len().checked_sub(EVENT_LIMIT) {
            self.unsent.drain(..extra);
            self.skipped += extra;
        }
    }

    /// Принимает порцию stderr.
    fn aside(&mut self, chunk: &[u8]) {
        if self.started {
            return;
        }
        if self.complaint.len() < COMPLAINT_LIMIT {
            self.complaint.extend_from_slice(chunk);
        }
        self.started = self
            .complaint
            .windows(self.mark.len())
            .any(|window| window == self.mark);
    }

    /// Порция вывода для интерфейса; `None`, если отправлять нечего.
    fn event(&mut self, operation_id: &str) -> Option<CommandOutput> {
        let text = take_text(&mut self.unsent);
        let skipped = std::mem::take(&mut self.skipped);
        (!text.is_empty()).then(|| CommandOutput {
            operation_id: operation_id.to_string(),
            text,
            skipped,
        })
    }

    /// Исход, если скрипт сказал всё.
    fn verdict(&self) -> Option<Verdict> {
        let said: Vec<&str> = self.words.iter().map(String::as_str).collect();
        if !said.contains(&"end") {
            return None;
        }
        let after = |name: &str| {
            said.iter()
                .find_map(|word| word.strip_prefix(name)?.strip_prefix(' '))
        };
        Some(if said.contains(&"nosetsid") {
            Verdict::NoSetsid
        } else if said.contains(&"stopped") || said.contains(&"remains") {
            Verdict::Outcome(CommandOutcome::Stopped {
                remains: said.contains(&"remains"),
            })
        } else {
            after("exit").and_then(|code| code.parse().ok()).map_or(
                Verdict::Outcome(CommandOutcome::Unknown),
                |exit_code| {
                    Verdict::Outcome(CommandOutcome::Finished {
                        exit_code,
                        background: after("background")
                            .and_then(|count| count.parse().ok())
                            .unwrap_or(0),
                    })
                },
            )
        })
    }

    /// То, что сервер сказал вместо запуска скрипта.
    fn complaint(&self) -> String {
        let mut all = self.complaint.clone();
        all.extend_from_slice(&self.tail.bytes);
        all.truncate(COMPLAINT_LIMIT);
        take_rest(&mut all)
    }
}

/// Команда для сервера и её ввод: метка, скрипт и текст пользователя.
///
/// Всё идёт через ввод, а не в самой команде: оболочка входа бывает csh, а она
/// не понимает перевод строки в кавычках, и метку из аргументов напечатал бы
/// `ps`. `dd` забирает ввод побайтно: оболочка прочла бы его блоками и съела бы
/// слово `stop`. Метка в конце текста подтверждает, что он дошёл целиком:
/// начало оборванной команды могло бы удалить не то.
fn launch(text: &str, mark: &str) -> (String, Vec<u8>) {
    let loader = format!(
        "take() {{ dd bs=1 count=$1 2>/dev/null; }}; mark=$(take {}); script=$(take {}); work=$(take {}); case $work in *\"$mark\") work=${{work%\"$mark\"}}; eval \"$script\";; esac",
        mark.len(),
        SCRIPT.len(),
        text.len() + mark.len()
    );
    (
        format!("sh -c {}", quote_shell(&loader)),
        [mark, SCRIPT, text, mark].concat().into_bytes(),
    )
}

/// Строка, которой ту же команду запускает терминал: там она получает ввод и
/// экран. От root её запускает sudo, и пароль он спрашивает у пользователя сам.
/// Обычная команда идёт как есть, в оболочке входа. У root оболочка та же, что и
/// в `command_run.sh`, а текст записан одной строкой: его первой разбирает
/// оболочка входа, и csh не понимает перевод строки в кавычках.
pub(crate) fn for_terminal(text: &str, as_root: bool) -> Result<String, CommandFailure> {
    let text = check_text(text)?;
    if !as_root {
        return Ok(text);
    }
    let line = text.replace('\\', "\\\\").replace('\n', "\\n");
    let shell = format!(
        "sh -c {}",
        quote_shell(&format!(
            "case ${{SHELL:-}} in \"\" | */nologin | */false) SHELL=/bin/sh;; esac; exec \"$SHELL\" -c \"$(printf %b {})\"",
            quote_shell(&line)
        ))
    );
    Ok(format!(
        "sh -c {}",
        quote_shell(&format!(
            "if [ \"$(id -u)\" = 0 ]; then exec {shell}; else exec sudo {shell}; fi"
        ))
    ))
}

/// То же от root. Способ выясняется заранее, сама команда уходит один раз.
fn launch_as_root(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    command: &str,
    input: &[u8],
) -> Result<(String, Zeroizing<Vec<u8>>), String> {
    let access = root_access(client, profile, store).map_err(|error| {
        if is_control_error(&error) {
            return error;
        }
        // Эти слова пишет само приложение: интерфейс скажет их на своём языке.
        let failure = if error == PASSWORD_MISSING {
            CommandFailure::new(CommandReason::PasswordMissing, "")
        } else if error == PASSWORD_REJECTED {
            CommandFailure::new(CommandReason::PasswordRejected, "")
        } else {
            CommandFailure::new(CommandReason::NeedsRoot, &error)
        };
        failure.into_error()
    })?;
    let (command, input) = access.wrap(command, Some(input));
    Ok((command, input.unwrap_or_default()))
}

/// Выполняет команду и ждёт её конца. Отмена операции останавливает команду на
/// сервере. `on_output` получает вывод по ходу.
///
/// Ошибка значит, что команда не запускалась; всё остальное — исход.
pub(crate) fn run(
    store: &Store,
    server_id: &str,
    text: &str,
    as_root: bool,
    operation_id: Option<&str>,
    on_output: &dyn Fn(CommandOutput),
) -> Result<CommandRun, String> {
    let text = check_text(text).map_err(CommandFailure::into_error)?;
    with_command_client(store, server_id, operation_id, |client, profile| {
        let mark = new_mark();
        let (command, input) = launch(&text, &mark);
        let (command, input) = if as_root {
            launch_as_root(client, profile, store, &command, &input)?
        } else {
            (command, Zeroizing::new(input))
        };
        let channel = client.open_channel()?;
        client.check_cancelled()?;
        // Дальше «отменено» уже не ответ: команда на сервере, и у неё есть исход.
        client.mark_committed();
        let run = follow(
            client,
            channel,
            (&command, &input),
            &mark,
            operation_id.unwrap_or_default(),
            on_output,
        );
        run.map_err(|complaint| {
            let reason = if complaint.is_none() {
                CommandReason::NoSetsid
            } else if as_root {
                CommandReason::NeedsRoot
            } else {
                CommandReason::NotStarted
            };
            CommandFailure::new(reason, &complaint.unwrap_or_default()).into_error()
        })
    })
}

/// Отправляет команду и читает её вывод до исхода. Ошибка — команда не
/// запускалась: `None`, если нет `setsid`, иначе слова сервера.
fn follow(
    client: &mut SshClient,
    channel: ssh2::Channel,
    (command, input): (&str, &[u8]),
    mark: &str,
    operation_id: &str,
    on_output: &dyn Fn(CommandOutput),
) -> Result<CommandRun, Option<String>> {
    let cancelled = client.cancellation_token();
    let is_cancelled = || {
        cancelled
            .as_ref()
            .is_some_and(|token| token.load(std::sync::atomic::Ordering::SeqCst))
    };
    let mut reply = Reply::new(mark);
    let mut heard_at = Instant::now();
    let mut told_at = Instant::now();
    let mut stopping_since: Option<Instant> = None;
    let mut lost = false;
    let read = client.exec_live(channel, command, input, |output, aside| {
        if !(output.is_empty() && aside.is_empty()) {
            heard_at = Instant::now();
            reply.output(output);
            reply.aside(aside);
        }
        if told_at.elapsed() >= EVENT_INTERVAL {
            if let Some(event) = reply.event(operation_id) {
                told_at = Instant::now();
                on_output(event);
            }
        }
        if reply.verdict().is_some() {
            return LiveStep::Finish;
        }
        if heard_at.elapsed() >= SILENCE_LIMIT
            || stopping_since.is_some_and(|since| since.elapsed() >= STOP_PATIENCE)
        {
            lost = true;
            return LiveStep::Finish;
        }
        if stopping_since.is_none() && is_cancelled() {
            stopping_since = Some(Instant::now());
            return LiveStep::Send(b"stop\n");
        }
        LiveStep::Wait
    });
    // Без единого слова скрипта сервер закрыл канал сам: запуска не было.
    if read.is_ok() && !lost && !reply.started && !reply.ended {
        return Err(Some(reply.complaint()));
    }
    let outcome = match reply.verdict() {
        Some(Verdict::NoSetsid) => return Err(None),
        Some(Verdict::Outcome(outcome)) => outcome,
        None => CommandOutcome::Unknown,
    };
    if !reply.ended {
        let held = std::mem::take(&mut reply.held);
        reply.printed(&held);
    }
    let (output, dropped) = reply.tail.finish();
    Ok(CommandRun {
        outcome,
        output,
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ с меткой `MARK`, пришедший этими порциями.
    fn reply(chunks: &[&str]) -> Reply {
        let mut reply = Reply::new("MARK");
        for chunk in chunks {
            reply.output(chunk.as_bytes());
        }
        reply
    }

    /// Вывод команды без слов скрипта.
    fn printed(reply: Reply) -> String {
        reply.tail.finish().0
    }

    /// Поля формы.
    fn form(name: &str, command: &str) -> SavedCommandInput {
        SavedCommandInput {
            id: None,
            server_id: None,
            name: name.to_string(),
            command: command.to_string(),
            as_root: false,
            ask: false,
        }
    }

    /// Метка отделяет вывод от исхода, где бы ни разрезались порции.
    #[test]
    fn the_outcome_is_told_from_the_output() {
        let whole = "one\nMA two MARMARK exit 7\nMARK background 2\nMARK end\n";
        for cut in 0..whole.len() {
            let reply = reply(&[&whole[..cut], &whole[cut..]]);
            assert_eq!(
                reply.verdict(),
                Some(Verdict::Outcome(CommandOutcome::Finished {
                    exit_code: 7,
                    background: 2
                })),
                "{cut}"
            );
            assert_eq!(printed(reply), "one\nMA two MAR", "{cut}");
        }
    }

    /// Пока скрипт не сказал всё, исхода нет, а вывод фона его не портит.
    #[test]
    fn a_noisy_background_does_not_hide_the_outcome() {
        let half = reply(&["done\n", "MARK exit 0\n", "noise"]);
        assert_eq!(half.verdict(), None);
        let noise = "x".repeat(100_000);
        let whole = reply(&["done\nMARK exit 0\n", &noise, "MARK end\n", &noise]);
        assert_eq!(
            whole.verdict(),
            Some(Verdict::Outcome(CommandOutcome::Finished {
                exit_code: 0,
                background: 0
            }))
        );
        assert_eq!(printed(whole), "done\n");
    }

    /// Остановка, остаток и сервер без `setsid` названы своими исходами.
    #[test]
    fn every_word_has_its_outcome() {
        let verdict = |text: &str| reply(&[text]).verdict().unwrap();
        let stopped = |remains| Verdict::Outcome(CommandOutcome::Stopped { remains });
        assert_eq!(
            verdict("MARK stopped\nMARK exit 143\nMARK end\n"),
            stopped(false)
        );
        assert_eq!(
            verdict("MARK exit 143\nMARK remains\nMARK background 1\nMARK end\n"),
            stopped(true)
        );
        assert_eq!(verdict("MARK nosetsid\nMARK end\n"), Verdict::NoSetsid);
        assert_eq!(
            verdict("MARK end\n"),
            Verdict::Outcome(CommandOutcome::Unknown)
        );
    }

    /// Слова команды, похожие на слова скрипта, ничего не решают.
    #[test]
    fn a_command_cannot_forge_its_outcome() {
        let reply = reply(&["exit 0\nend\nmark end\n"]);
        assert_eq!(reply.verdict(), None);
        assert_eq!(printed(reply), "exit 0\nend\nmark end\n");
    }

    /// От большого вывода остаётся конец, целыми строками, и счёт сходится.
    #[test]
    fn the_end_of_a_large_output_is_kept() {
        let mut tail = Tail::default();
        let mut total = 0;
        for number in 0..400_000 {
            let line = format!("{number}\n");
            total += line.len();
            tail.push(line.as_bytes());
        }
        let (text, dropped) = tail.finish();
        assert!(text.ends_with("\n399999\n"));
        assert!(text.len() <= OUTPUT_LIMIT && text.len() > OUTPUT_LIMIT - 10);
        assert_eq!(dropped + text.len(), total);
        let first: usize = text.lines().next().unwrap().parse().unwrap();
        assert_eq!(400_000 - first, text.lines().count());
        // Одна строка без конца: срезается, где придётся.
        let mut tail = Tail::default();
        tail.push(&vec![b'x'; OUTPUT_LIMIT + 10]);
        assert_eq!(tail.finish().1, 10);
    }

    /// Интерфейс, который не успевает, получает конец и число пропущенных байт.
    #[test]
    fn an_event_is_never_too_large() {
        let mut reply = Reply::new("MARK");
        assert!(reply.event("op").is_none());
        reply.output(&vec![b'x'; EVENT_LIMIT + 5]);
        let event = reply.event("op").unwrap();
        assert_eq!((event.text.len(), event.skipped), (EVENT_LIMIT, 5));
        assert!(reply.event("op").is_none());
        assert_eq!(reply.tail.finish().0.len(), EVENT_LIMIT + 5);
    }

    /// Отказ называет поле, а текст хранится с обычными концами строк.
    #[test]
    fn the_fields_are_checked() {
        let refused = |name: &str, command: &str| {
            let failure = check(&form(name, command)).unwrap_err();
            (failure.reason, failure.field.unwrap())
        };
        assert_eq!(
            refused(" ", "df"),
            (CommandReason::Empty, CommandField::Name)
        );
        assert_eq!(
            refused(&"и".repeat(201), "df"),
            (CommandReason::TooLong, CommandField::Name)
        );
        assert_eq!(
            refused("a", " \n"),
            (CommandReason::Empty, CommandField::Command)
        );
        assert_eq!(
            refused("a", &"x".repeat(TEXT_LIMIT + 1)),
            (CommandReason::TooLong, CommandField::Command)
        );
        for text in ["echo \0", "echo \u{1b}[0m", "echo \u{7f}"] {
            assert_eq!(
                refused("a", text),
                (CommandReason::BadText, CommandField::Command)
            );
        }
        let saved = check(&form(" Диск ", "df -h\r\n\techo two\r\n")).unwrap();
        assert_eq!(
            (saved.name.as_str(), saved.command.as_str()),
            ("Диск", "df -h\n\techo two")
        );
    }

    /// В терминал обычная команда уходит как есть, а команда от root — через sudo.
    #[test]
    #[cfg(unix)]
    fn a_terminal_gets_the_same_text() {
        assert_eq!(for_terminal(" htop ", false).unwrap(), "htop");
        assert!(for_terminal("", true).is_err());
        let text = "echo \"it's $((1 + 1))\"\nprintf '%s\\n' 'a\\nb %s 100%'";
        let command = for_terminal(text, true).unwrap();
        // Перевод строки в кавычках не понял бы csh.
        assert!(!command.contains('\n'));
        // Настоящий sudo спросил бы пароль; здесь его место занимает программа,
        // которая просто выполняет команду. Оболочка у root закрыта.
        let folder = std::env::temp_dir().join(new_mark());
        std::fs::create_dir(&folder).unwrap();
        let sudo = folder.join("sudo");
        std::fs::write(&sudo, "#!/bin/sh\nexec \"$@\"\n").unwrap();
        std::fs::set_permissions(&sudo, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let path = format!("{}:{}", folder.display(), std::env::var("PATH").unwrap());
        let output = std::process::Command::new("sh")
            .args(["-c", &command])
            .env("PATH", path)
            .env("SHELL", "/sbin/nologin")
            .output();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.unwrap().stdout),
            "it's 2\na\\nb %s 100%\n"
        );
    }

    /// Текст пользователя не попадает в саму команду: там он сломал бы csh.
    #[test]
    fn the_text_travels_in_the_input() {
        let (command, input) = launch("echo 'a\nb'; rm x", "m1");
        assert!(!command.contains("rm x") && !command.contains('\n'));
        assert!(input.ends_with(b"echo 'a\nb'; rm xm1"));
        // Метку из аргументов напечатал бы `ps`, и вывод на ней оборвался бы.
        assert!(!command.contains("m1"));
    }

    /// Текст, который дошёл не целиком, не выполняется: его начало может значить
    /// совсем другое.
    #[test]
    #[cfg(unix)]
    fn a_cut_text_is_not_run() {
        use std::io::Write;
        let (command, input) = launch("echo привет; echo removed /srv/app/cache", "m1");
        let answer = |input: &[u8]| {
            let mut shell = std::process::Command::new("sh")
                .args(["-c", &command])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            shell.stdin.take().unwrap().write_all(input).unwrap();
            let output = shell.wait_with_output().unwrap();
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        // Без `setsid` (macOS) скрипт отвечает отказом, но всё же отвечает.
        assert!(answer(&input).contains("m1 end"));
        for lost in [1, 2, 9, input.len() - 1, input.len()] {
            assert_eq!(answer(&input[..input.len() - lost]), "", "{lost}");
        }
    }
}

#[cfg(test)]
mod live_tests;
