//! Терминалы на настоящих серверах: Alpine (`sbx-alpine-1`) и Debian с systemd
//! (`sbx-debian-systemd`). Серверы и запуск описаны в `remote_write::live_tests`.

use super::*;
use crate::long_session::SessionEnd;
use crate::server_call::ServerCall;
use crate::ssh::live_tests::Live;
use crate::tunnels::live_tests::{middleman, NARROW, PASSES, SILENT};
use std::sync::Mutex;
use std::thread;
use std::time::Instant;
use uuid::Uuid;

/// Порты Alpine и Debian: устройство процессов у них разное.
const PORTS: [u16; 2] = [2221, 2225];

/// Открытый терминал и всё, что он сообщил.
struct Screen {
    sessions: Terminals,
    id: String,
    signals: mpsc::Receiver<TerminalSignal>,
    /// Напечатанное.
    text: String,
    end: Option<SessionEnd>,
    /// Подтверждать ли показанное.
    keeps_up: bool,
    /// Хранилище живёт, пока живёт терминал.
    live: Live,
    server: String,
}

impl Screen {
    /// Открывает терминал от root на сервере с этим портом.
    fn open(port: u16, command: Option<&str>) -> Self {
        let live = Live::new();
        let server = live.trusted_server(port).id;
        let sessions = Terminals::default();
        let (sender, signals) = mpsc::channel();
        let sender = Mutex::new(sender);
        let request = TerminalRequest {
            session_id: Uuid::new_v4().to_string(),
            server_id: server.clone(),
            size: ScreenSize {
                cols: 100,
                rows: 30,
            },
            command: command.map(str::to_string),
        };
        start(&live.store, &sessions, &request, None, move |signal| {
            // Тест мог уже закончиться.
            let _ = sender.lock().unwrap().send(signal);
        })
        .unwrap();
        Self {
            sessions,
            id: request.session_id,
            signals,
            text: String::new(),
            end: None,
            keeps_up: true,
            live,
            server,
        }
    }

    /// Набирает текст.
    fn send(&self, text: &str) {
        input(&self.sessions, &self.id, text.to_string()).unwrap();
    }

    /// Принимает сообщения, пока условие не выполнится; не дольше `seconds`.
    fn until(&mut self, seconds: u64, done: impl Fn(&Self) -> bool) -> Duration {
        let since = Instant::now();
        while !done(self) {
            let left = Duration::from_secs(seconds).saturating_sub(since.elapsed());
            match self.signals.recv_timeout(left) {
                Ok(TerminalSignal::Output { data, size }) => {
                    self.text.push_str(&data);
                    if self.keeps_up {
                        seen(&self.sessions, &self.id, size);
                    }
                }
                Ok(TerminalSignal::Ended(end)) => self.end = Some(end),
                Err(_) => {
                    let tail: String = self.text.chars().rev().take(300).collect();
                    panic!(
                        "no answer; the end of the screen: {:?}",
                        tail.chars().rev().collect::<String>()
                    );
                }
            }
        }
        since.elapsed()
    }

    /// Ждёт этот текст на экране.
    fn see(&mut self, text: &str) -> Duration {
        self.until(10, |screen| screen.text.contains(text))
    }

    /// Что работает, по мнению приложения.
    fn job(&self) -> TerminalJob {
        job(&self.sessions, &self.id)
    }

    /// Команда от root по другому соединению.
    fn sh(&self, command: &str) -> String {
        crate::ssh::with_client(
            &ServerCall::new(&self.live.store, &self.server),
            |client, _| client.exec(command),
        )
        .unwrap()
        .stdout
        .trim()
        .to_string()
    }
}

/// Размер, который меняют посреди большой вставки по узкой связи, доходит и не
/// останавливает терминал: незаконченный пакет libssh2 нужно дослать первым.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_resize_during_a_large_paste_does_not_stop_the_terminal() {
    const PASTED: usize = 900_000;
    let wire = middleman(PORTS[0]);
    let mut screen = Screen::open(wire.port, None);
    screen.send(&format!(
        "stty -icanon -echo; echo rea''dy; head -c {PASTED} >/dev/null; stty icanon echo; echo do''ne\r"
    ));
    screen.see("ready");
    wire.set(NARROW);
    // Мелкие порции: размер чаще приходится на полный буфер системы.
    for _ in 0..PASTED / 600 {
        screen.send(&"x".repeat(600));
    }
    for step in 0..300 {
        let size = ScreenSize {
            cols: 60 + step % 40,
            rows: 20,
        };
        resize(&screen.sessions, &screen.id, size).unwrap();
        thread::sleep(Duration::from_millis(10));
    }
    wire.set(PASSES);
    screen.until(20, |screen| screen.text.contains("done"));
    screen.send("stty size\r");
    screen.see("20 79");
}

/// Ввод, вывод с русскими буквами, размер экрана и конец оболочки с кодом.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_shell_answers_and_ends_with_its_code() {
    for port in PORTS {
        let mut screen = Screen::open(port, None);
        screen.send("printf 'при%s\\n' вет; stty size\r");
        screen.see("привет");
        screen.see("30 100");
        let size = ScreenSize { cols: 77, rows: 22 };
        resize(&screen.sessions, &screen.id, size).unwrap();
        screen.send("sleep 0.3; stty size\r");
        screen.see("22 77");
        // Много разрезанных символов подряд.
        screen.send(
            "i=0; while [ $i -lt 3000 ]; do printf 'жук'; i=$((i+1)); done; echo; echo do''ne\r",
        );
        screen.see("done");
        assert!(!screen.text.contains('\u{FFFD}'), "a letter is broken");
        screen.send("exit 3\r");
        screen.until(10, |screen| screen.end.is_some());
        assert_eq!(screen.end, Some(SessionEnd::Exited { status: Some(3) }));
        assert!(screen.sessions.find(&screen.id).is_none());
    }
}

/// Команда вместо оболочки: её код, сигнал вместо кода и занятость, пока она
/// работает.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_command_ends_with_its_code() {
    for port in PORTS {
        let mut screen = Screen::open(port, Some("echo started; sleep 1; exit 7"));
        screen.see("started");
        assert_eq!(screen.job(), TerminalJob::Running { name: None });
        screen.until(10, |screen| screen.end.is_some());
        assert_eq!(screen.end, Some(SessionEnd::Exited { status: Some(7) }));
        assert_eq!(screen.job(), TerminalJob::Idle);

        let mut screen = Screen::open(port, Some("echo started; kill -9 $$"));
        screen.until(10, |screen| screen.end.is_some());
        assert_eq!(screen.end, Some(SessionEnd::Exited { status: None }));
    }
}

/// Бесконечный вывод ждёт показа на сервере, а Ctrl+C прерывает его быстро.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_an_endless_output_is_held_and_interrupted() {
    for port in PORTS {
        let mut screen = Screen::open(port, None);
        screen.keeps_up = false;
        screen.send("yes 0123456789012345678901234567890123456789\r");
        thread::sleep(Duration::from_secs(2));
        let unseen = || {
            let terminal = screen.sessions.find(&screen.id).unwrap();
            terminal.unseen.load(Ordering::Relaxed)
        };
        let held = unseen();
        assert!((400_000..700_000).contains(&held), "{held}");
        // Показанное освобождает место, и вывод идёт дальше.
        screen.keeps_up = true;
        seen(&screen.sessions, &screen.id, held);
        let shown = screen.text.len();
        let since = Instant::now();
        screen.until(30, |screen| screen.text.len() > shown + 20_000_000);
        println!("{port}: 20 MB in {:?}", since.elapsed());
        // Поиск слова в накопленных мегабайтах сам занял бы секунды.
        screen.text.clear();
        screen.send("\u{3}");
        let stopped = Instant::now();
        screen.send("echo in''terrupted\r");
        screen.see("interrupted");
        println!("{port}: interrupted in {:?}", stopped.elapsed());
        assert!(stopped.elapsed() < Duration::from_secs(1), "{port}");
    }
}

/// Простой, программа, фоновая и остановленная; закрытие снимает то, что работало.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_the_program_of_a_terminal_is_named() {
    for port in PORTS {
        let mut screen = Screen::open(port, None);
        screen.send("echo re''ady\r");
        screen.see("ready");
        assert_eq!(screen.job(), TerminalJob::Idle);
        // Переживёт закрытие терминала, и спрашивать о ней незачем.
        screen.send("nohup sleep 70.5 >/dev/null 2>&1 &\r");
        thread::sleep(Duration::from_millis(400));
        assert_eq!(screen.job(), TerminalJob::Idle, "{port}");
        let sleeps = || TerminalJob::Running {
            name: Some("sleep".to_string()),
        };
        // Оболочка Alpine оставляет фоновую программу работать, bash обрывает.
        screen.send("sleep 71.5 &\r");
        thread::sleep(Duration::from_millis(400));
        let background = if port == PORTS[0] {
            TerminalJob::Idle
        } else {
            sleeps()
        };
        assert_eq!(screen.job(), background, "{port}");
        screen.send("kill $!; sleep 71.7\r");
        thread::sleep(Duration::from_millis(400));
        screen.send("\u{1a}");
        thread::sleep(Duration::from_millis(400));
        assert_eq!(screen.job(), sleeps(), "{port}");
        screen.send("fg\r");
        thread::sleep(Duration::from_millis(300));
        screen.send("\u{3}");
        thread::sleep(Duration::from_millis(400));
        assert_eq!(screen.job(), TerminalJob::Idle, "{port}");
        screen.send("sleep 72.5\r");
        thread::sleep(Duration::from_millis(400));
        assert_eq!(screen.job(), sleeps(), "{port}");
        // Терминал после вопроса работает как прежде.
        screen.send("\u{3}");
        screen.send("echo af''ter; sleep 73.5\r");
        screen.see("after");
        screen.sessions.close(&screen.id);
        screen.until(5, |screen| screen.end.is_some());
        assert_eq!(screen.end, Some(SessionEnd::Closed));
        thread::sleep(Duration::from_millis(500));
        assert_eq!(
            screen.sh("cat /proc/[0-9]*/cmdline | tr '\\0' ' ' | grep -o 'sleep 73[.]5'"),
            ""
        );
        screen.sh("pkill -f 'sleep 70[.]5'");
        screen.sh("pkill -f 'sleep 71[.]5'");
    }
}

/// Молчащая связь замечена, а вопрос о программе не ждёт её дольше двух секунд.
#[test]
#[ignore = "needs the SSH test servers"]
fn live_a_silent_connection_is_noticed() {
    let wire = middleman(2221);
    let mut screen = Screen::open(wire.port, None);
    screen.send("echo re''ady\r");
    screen.see("ready");
    // Живая, но тихая связь потерянной не считается.
    assert!(screen
        .signals
        .recv_timeout(Duration::from_secs(20))
        .is_err());
    wire.set(SILENT);
    let asked = Instant::now();
    assert_eq!(screen.job(), TerminalJob::Unknown);
    assert!(asked.elapsed() < Duration::from_millis(2500));
    let noticed = screen.until(45, |screen| screen.end.is_some());
    println!("a silent connection noticed in {noticed:?}");
    assert!(matches!(screen.end, Some(SessionEnd::Lost { .. })));
}
