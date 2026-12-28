//! Выполнение команды на сервере: ввод, оба потока вывода и условия, на которых
//! её перестают ждать.
//!
//! Чтение не знает о канале SSH: оно работает с [`Running`], поэтому пределы,
//! молчание, отмена и конец потоков проверяются без сети.

use super::operations::Cancellation;
use super::shell::script_command;
use super::SshClient;
use crate::AppError;
use ssh2::{Channel, Stream};
use std::io::{self, ErrorKind, Read, Write};
use std::thread;
use std::time::{Duration, Instant};

/// Сколько молчания терпит обычная команда.
pub(crate) const COMMAND_TIMEOUT: Duration = Duration::from_secs(35);
/// Сколько молчания терпит действительно долгая работа: пересборка Compose,
/// загрузка образов, обновление пакетов. Отмена действует и здесь.
pub(crate) const LONG_COMMAND_TIMEOUT: Duration = Duration::from_secs(300);
/// Сколько байтов каждого потока хранится, если вызывающий не задал своего
/// предела: ни одна команда не может занять память без ограничения.
pub(crate) const DEFAULT_OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
/// Сколько читать за раз.
const CHUNK: usize = 32 * 1024;
/// Сколько отдыхать, если от команды ничего не пришло.
const PAUSE: Duration = Duration::from_millis(25);

/// Ответ команды: оба потока и код выхода.
#[derive(Debug, Clone, Default)]
pub(crate) struct Output<T> {
    pub stdout: T,
    pub stderr: T,
    pub exit_code: i32,
    /// Один из потоков не поместился в предел, и лишнее отброшено.
    pub truncated: bool,
}

/// Ответ текстом: байты, которые не текст, заменены.
pub(crate) type ExecOutput = Output<String>;
/// Ответ байт в байт.
pub(crate) type RawOutput = Output<Vec<u8>>;

impl RawOutput {
    /// Переводит ответ в текст.
    pub(crate) fn into_text(self) -> ExecOutput {
        let text = |bytes: Vec<u8>| {
            String::from_utf8(bytes)
                .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
        };
        ExecOutput {
            stdout: text(self.stdout),
            stderr: text(self.stderr),
            exit_code: self.exit_code,
            truncated: self.truncated,
        }
    }
}

impl ExecOutput {
    /// Вывод команды, если она закончилась успешно, иначе — её ошибка.
    pub(crate) fn successful(self) -> Result<String, AppError> {
        match self.exit_code {
            0 => Ok(self.stdout),
            _ => Err(command_error(&self).into()),
        }
    }

    /// Ответ, если он поместился в свой предел `limit`: по части ответа скрипта
    /// судить нельзя.
    pub(crate) fn whole(self, limit: usize) -> Result<Self, AppError> {
        if self.truncated {
            return Err(format!("Remote script output exceeded the {limit} byte limit").into());
        }
        Ok(self)
    }
}

/// Сколько брать из вывода команды и когда перестать её ждать.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    /// Сколько байтов каждого потока оставить; остальное читается и
    /// отбрасывается.
    pub output: usize,
    /// Сколько команда может молчать.
    pub silence: Duration,
    /// Прекращает ли ожидание отмена операции. Выключают для шага, который
    /// нельзя бросать на середине.
    pub cancellable: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            output: DEFAULT_OUTPUT_LIMIT,
            silence: COMMAND_TIMEOUT,
            cancellable: true,
        }
    }
}

/// Что делать дальше команде, вывод которой читается по ходу (`exec_live`).
pub(crate) enum LiveStep {
    /// Читать дальше.
    Wait,
    /// Дописать это во ввод команды и читать дальше.
    Send(&'static [u8]),
    /// Закончить, не дожидаясь конца вывода.
    Finish,
}

/// Идущая команда. Чтение и запись не ждут: если сейчас нельзя, они отвечают
/// `WouldBlock`.
trait Running {
    /// Читает пришедшую часть stdout.
    fn output(&mut self, buffer: &mut [u8]) -> io::Result<usize>;
    /// Читает пришедшую часть stderr.
    fn complaint(&mut self, buffer: &mut [u8]) -> io::Result<usize>;
    /// Дописывает во ввод, сколько поместится.
    fn send(&mut self, bytes: &[u8]) -> io::Result<usize>;
    /// Закрыт ли вывод. Пока есть что прочитать — нет.
    fn is_over(&self) -> bool;
}

/// Команда в канале SSH.
struct OnChannel {
    channel: Channel,
    errors: Stream,
}

impl OnChannel {
    /// Запускает команду в открытом канале.
    fn start(mut channel: Channel, command: &str) -> Result<Self, AppError> {
        channel
            .exec(command)
            .map_err(|error| format!("Could not execute remote command: {error}"))?;
        let errors = channel.stderr();
        Ok(Self { channel, errors })
    }

    /// Отдаёт команде ввод целиком. Сессия в это время должна ждать.
    fn feed(&mut self, input: &[u8]) -> Result<(), AppError> {
        self.channel
            .write_all(input)
            .map_err(|error| format!("Could not send command input: {error}").into())
    }

    /// Закрывает ввод: больше ничего не будет.
    fn end_input(&mut self) -> Result<(), AppError> {
        self.channel
            .send_eof()
            .map_err(|error| format!("Could not finish command input: {error}").into())
    }

    /// Ждёт, пока сервер закроет канал, и возвращает код выхода.
    fn exit_code(mut self) -> Result<i32, AppError> {
        self.channel
            .wait_close()
            .map_err(|error| format!("Could not close remote command: {error}"))?;
        // Для процесса, убитого сигналом, libssh2 отдаёт код 0: без этой
        // проверки прерванная команда выглядела бы успешной.
        let killed = self.channel.exit_signal().ok();
        if let Some(signal) = killed.and_then(|status| status.exit_signal) {
            return Err(format!("The remote command was stopped by signal {signal}").into());
        }
        Ok(self.channel.exit_status().unwrap_or(-1))
    }
}

impl Running for OnChannel {
    fn output(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.channel.read(buffer)
    }

    fn complaint(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.errors.read(buffer)
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.channel.write(bytes)
    }

    fn is_over(&self) -> bool {
        self.channel.eof()
    }
}

/// Сколько удалось передать сейчас; ноль, если надо подождать.
fn done_now(answer: io::Result<usize>) -> io::Result<usize> {
    match answer {
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
            Ok(0)
        }
        answer => answer,
    }
}

/// Читает команду, пока она не закроет вывод или пока `watch` не скажет хватит.
/// `watch` получает новые части stdout и stderr после каждого чтения, в том числе
/// пустого. Ошибка — связь оборвалась.
fn follow(
    command: &mut impl Running,
    mut watch: impl FnMut(&[u8], &[u8]) -> LiveStep,
) -> Result<(), AppError> {
    let (mut output, mut complaint) = (vec![0; CHUNK], vec![0; CHUNK]);
    let mut unsent: Vec<u8> = Vec::new();
    loop {
        let printed = done_now(command.output(&mut output))
            .map_err(|error| format!("Could not read remote output: {error}"))?;
        let said = done_now(command.complaint(&mut complaint))
            .map_err(|error| format!("Could not read remote error output: {error}"))?;
        match watch(&output[..printed], &complaint[..said]) {
            LiveStep::Wait => {}
            LiveStep::Send(bytes) => unsent.extend_from_slice(bytes),
            LiveStep::Finish => return Ok(()),
        }
        if !unsent.is_empty() {
            match done_now(command.send(&unsent)) {
                Ok(sent) => drop(unsent.drain(..sent)),
                // Команда могла закончиться раньше, чем дошло слово.
                Err(_) => unsent.clear(),
            }
        }
        // После конца не читают: сервер мог уже закрыть и само соединение, а
        // вывод к этому времени дошёл целиком.
        if command.is_over() {
            return Ok(());
        }
        if printed == 0 && said == 0 {
            thread::sleep(PAUSE);
        }
    }
}

/// Собирает вывод команды и решает, когда перестать её ждать.
struct Reading {
    limits: Limits,
    cancellation: Cancellation,
    output: RawOutput,
    /// Когда команда в последний раз что-то сказала.
    heard_at: Instant,
    /// Почему её перестали ждать раньше конца.
    given_up: Option<AppError>,
}

impl Reading {
    /// Начинает отсчёт молчания.
    fn new(limits: Limits, cancellation: Cancellation) -> Self {
        Self {
            limits,
            cancellation,
            output: RawOutput::default(),
            heard_at: Instant::now(),
            given_up: None,
        }
    }

    /// Забирает новые части обоих потоков.
    fn take(&mut self, printed: &[u8], said: &[u8]) -> LiveStep {
        let limit = self.limits.output;
        for (kept, chunk) in [
            (&mut self.output.stdout, printed),
            (&mut self.output.stderr, said),
        ] {
            let room = limit.saturating_sub(kept.len()).min(chunk.len());
            kept.extend_from_slice(&chunk[..room]);
            self.output.truncated |= room < chunk.len();
        }
        if !(printed.is_empty() && said.is_empty()) {
            self.heard_at = Instant::now();
        }
        if self.cancellation.is_requested() {
            self.given_up = Some(AppError::CANCELLED);
        } else if self.heard_at.elapsed() > self.limits.silence {
            let seconds = self.limits.silence.as_secs();
            let reason = format!("Remote command timed out after {seconds} seconds without output");
            self.given_up = Some(reason.into());
        }
        match self.given_up {
            Some(_) => LiveStep::Finish,
            None => LiveStep::Wait,
        }
    }

    /// Собранный вывод; кода выхода в нём ещё нет.
    fn finish(self) -> Result<RawOutput, AppError> {
        match self.given_up {
            Some(error) => Err(error),
            None => self.cancellation.check().map(|()| self.output),
        }
    }
}

impl SshClient {
    /// Выполняет команду и возвращает её вывод байт в байт. Код выхода не считается
    /// ошибкой. Ошибка — обрыв связи, отмена, молчание дольше срока и смерть
    /// команды от сигнала; сама команда на сервере при этом может ещё идти.
    pub(crate) fn exec_raw(
        &mut self,
        command: &str,
        input: Option<&[u8]>,
        limits: Limits,
    ) -> Result<RawOutput, AppError> {
        let cancellation = if limits.cancellable {
            self.cancellation_token()
        } else {
            Cancellation::default()
        };
        cancellation.check()?;
        let channel = self
            .session
            .channel_session()
            .map_err(|error| format!("Could not open SSH command channel: {error}"))?;
        let mut running = OnChannel::start(channel, command)?;
        if let Some(input) = input {
            // Скрипт, который ещё не отправлен, и не начнётся.
            cancellation.check()?;
            running.feed(input)?;
            running.end_input()?;
        }
        let mut reading = Reading::new(limits, cancellation);
        self.set_nonblocking();
        let read = follow(&mut running, |printed, said| reading.take(printed, said))
            .and_then(|()| reading.finish());
        let output = match read {
            Ok(output) => output,
            Err(error) => {
                self.abandon(running);
                return Err(error);
            }
        };
        self.set_blocking();
        let exit_code = running.exit_code()?;
        Ok(RawOutput {
            exit_code,
            ..output
        })
    }

    /// Выполняет команду, отдавая её stdout и stderr по мере прихода. После
    /// каждого чтения, в том числе пустого, `watch` решает, что делать дальше.
    /// Срока ожидания и отмены здесь нет: за ними следит вызывающий.
    ///
    /// Канал открывает вызывающий: пока его нет, команда точно не отправлена.
    /// Ввод остаётся открытым до конца. `Ok` — `watch` закончил сам или сервер
    /// закрыл вывод; ошибка — связь оборвалась, и что стало с командой,
    /// неизвестно.
    pub(crate) fn exec_live(
        &mut self,
        channel: Channel,
        command: &str,
        input: &[u8],
        watch: impl FnMut(&[u8], &[u8]) -> LiveStep,
    ) -> Result<(), AppError> {
        let mut running = OnChannel::start(channel, command)?;
        running.feed(input)?;
        self.set_nonblocking();
        let read = follow(&mut running, watch);
        self.abandon(running);
        read
    }

    /// Закрывает канал команды, не дожидаясь её конца. Делается это, пока сессия
    /// не ждёт: ждущая простояла бы, пока на сервере жив процесс, а он может
    /// работать ещё долго.
    fn abandon(&mut self, running: OnChannel) {
        drop(running);
        self.set_blocking();
    }

    /// Выполняет команду и возвращает её вывод текстом. Код выхода не считается
    /// ошибкой.
    pub(crate) fn exec(&mut self, command: &str) -> Result<ExecOutput, AppError> {
        self.exec_with_input(command, None)
    }

    /// То же, но с вводом для команды.
    pub(crate) fn exec_with_input(
        &mut self,
        command: &str,
        input: Option<&[u8]>,
    ) -> Result<ExecOutput, AppError> {
        self.exec_raw(command, input, Limits::default())
            .map(RawOutput::into_text)
    }

    /// Выполняет команду и возвращает её stdout; ненулевой код — ошибка.
    pub(crate) fn exec_ok(&mut self, command: &str) -> Result<String, AppError> {
        self.exec(command)?.successful()
    }

    /// Выполняет команду со своими пределами вывода и молчания.
    pub(crate) fn exec_bounded_with_timeout(
        &mut self,
        command: &str,
        max_output_bytes: usize,
        silence: Duration,
    ) -> Result<ExecOutput, AppError> {
        self.exec_raw(command, None, Limits::within(max_output_bytes, silence))
            .map(RawOutput::into_text)
    }

    /// Выполняет POSIX-скрипт и возвращает его stdout. Ненулевой код и вывод сверх
    /// предела — ошибки.
    pub(crate) fn exec_posix_script_bounded(
        &mut self,
        script: &str,
        arguments: &[&str],
        max_output_bytes: usize,
    ) -> Result<String, AppError> {
        self.exec_posix_script_bounded_with_timeout(
            script,
            arguments,
            max_output_bytes,
            COMMAND_TIMEOUT,
        )
    }

    /// То же со своим сроком молчания.
    pub(crate) fn exec_posix_script_bounded_with_timeout(
        &mut self,
        script: &str,
        arguments: &[&str],
        max_output_bytes: usize,
        silence: Duration,
    ) -> Result<String, AppError> {
        self.exec_script(script, arguments, max_output_bytes, silence)?
            .successful()
    }

    /// Выполняет скрипт, который собирает сведения и пропускает то, чего
    /// сервер не дал. Возвращает вывод с любым кодом выхода: чего в выводе
    /// нет, решает вызывающий. Ошибка — обрыв, отмена и вывод сверх предела.
    pub(crate) fn exec_posix_survey(
        &mut self,
        script: &str,
        max_output_bytes: usize,
    ) -> Result<ExecOutput, AppError> {
        self.exec_script(script, &[], max_output_bytes, COMMAND_TIMEOUT)
    }

    /// Передаёт скрипт оболочке через ввод. Вывод сверх предела — ошибка.
    fn exec_script(
        &mut self,
        script: &str,
        arguments: &[&str],
        max_output_bytes: usize,
        silence: Duration,
    ) -> Result<ExecOutput, AppError> {
        self.exec_raw(
            &script_command(arguments),
            Some(script.as_bytes()),
            Limits::within(max_output_bytes, silence),
        )?
        .into_text()
        .whole(max_output_bytes)
    }
}

impl Limits {
    /// Свои пределы вывода и молчания; отмена действует.
    fn within(output: usize, silence: Duration) -> Self {
        Self {
            output,
            silence,
            ..Self::default()
        }
    }
}

/// Слова неудачной команды: её stderr, без него stdout, а если она промолчала —
/// что значит её код.
pub(crate) fn command_error(output: &ExecOutput) -> String {
    let said = [&output.stderr, &output.stdout]
        .map(|stream| stream.trim())
        .into_iter()
        .find(|stream| !stream.is_empty());
    if let Some(said) = said {
        return said.to_string();
    }
    let code = output.exit_code;
    let meaning = match code {
        126 => "The remote program exists but could not be executed. Check its permissions and architecture",
        127 => "The remote command was not found. The required program may not be installed or available in PATH",
        130 => "The remote command was interrupted",
        137 => "The remote command was killed, commonly because the system ran out of memory",
        143 => "The remote command was terminated",
        _ => "The remote command failed without any message",
    };
    format!("{meaning} (exit status {code}).")
}

/// Похож ли вывод на отказ в правах. Годится для собственных проб приложения
/// и для чтения, которое можно повторить: в выводе изменяющей команды эти
/// слова могла напечатать чужая программа.
pub(crate) fn is_permission_error(output: &ExecOutput) -> bool {
    is_permission_message(&output.stderr) || is_permission_message(&output.stdout)
}

/// То же, что `is_permission_error`, для готового текста ошибки.
pub(crate) fn is_permission_message(message: &str) -> bool {
    /// Слова отказа, в нижнем регистре.
    const REFUSALS: [&str; 6] = [
        "permission denied",
        "insufficient permissions",
        "operation not permitted",
        "not authorized",
        "access denied",
        "must be root",
    ];
    let message = message.to_ascii_lowercase();
    REFUSALS.iter().any(|words| message.contains(words))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod live_tests;
