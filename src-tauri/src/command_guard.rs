//! Граница между интерфейсом и командами: сбой внутри команды становится
//! ответом.
//!
//! Паника в асинхронной команде Tauri пропадает вместе с её задачей: ответа нет,
//! и очередь операций интерфейса ждёт его вечно. Поэтому команда выполняется
//! здесь, в отдельном потоке, и отвечает в любом случае.

use crate::crash::{survive, CRASHED};
use crate::AppError;
use tauri::ipc::Invoke;
use tauri::Runtime;

/// Команды, которые выполняются сразу, в потоке окна. Их порядок важен (ввод
/// терминала, подтверждения вывода, начало и конец отсчёта) или они трогают меню;
/// ждать им нечего.
const IMMEDIATE: [&str; 14] = [
    "get_startup_error",
    "forecast_cron_schedule",
    "check_new_account",
    "check_firewall_rule",
    "inspect_public_key",
    "get_terminal_command",
    "log_stream_shown",
    "close_log_stream",
    "terminal_input",
    "terminal_resize",
    "terminal_seen",
    "close_terminal",
    "set_quit_label",
    "set_watch_pulse",
];

/// Обработчик вызовов интерфейса вокруг `commands` — списка из
/// `generate_handler!`.
///
/// Команды в списке обычные, не `async`: такая отвечает сама и в том же потоке,
/// поэтому её панику видно здесь. Поток окна она при этом не занимает.
pub(crate) fn guarded<R: Runtime>(
    commands: fn(Invoke<R>) -> bool,
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let command = invoke.message.command().to_string();
        let immediate = IMMEDIATE.contains(&command.as_str());
        let resolver = invoke.resolver.clone();
        let answer = move || match survive(|| commands(invoke)) {
            Some(true) => {}
            Some(false) => resolver.reject(format!("Command {command} not found")),
            None => resolver.reject(AppError::Crashed { message: CRASHED }),
        };
        if immediate {
            answer();
        } else {
            tauri::async_runtime::spawn_blocking(answer);
        }
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    use tauri::webview::InvokeRequest;

    /// Адрес страницы приложения: вызов с другого Tauri отклоняет сам.
    pub(crate) const PAGE: &str = if cfg!(windows) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };

    /// Команда, внутри которой случается паника.
    #[tauri::command]
    fn broken() -> Result<(), AppError> {
        panic!("a test panic");
    }

    /// Она же среди тех, что выполняются сразу.
    #[tauri::command]
    fn terminal_seen() {
        panic!("a test panic");
    }

    /// Исправная команда: отвечает, в потоке ли окна её выполнили.
    #[tauri::command]
    fn sound(window: tauri::State<'_, thread::ThreadId>) -> bool {
        thread::current().id() == *window
    }

    /// Ответы команд так, как их получает интерфейс. Команда без ответа — ошибка
    /// теста, а не вечное ожидание.
    fn answers(
        commands: &'static [&'static str],
    ) -> Vec<Result<serde_json::Value, serde_json::Value>> {
        let (sender, answers) = mpsc::channel();
        thread::spawn(move || {
            let app = mock_builder()
                .manage(thread::current().id())
                .invoke_handler(guarded(tauri::generate_handler![
                    broken,
                    terminal_seen,
                    sound
                ]))
                .build(mock_context(noop_assets()))
                .unwrap();
            let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
                .build()
                .unwrap();
            for command in commands {
                let request = InvokeRequest {
                    cmd: command.to_string(),
                    callback: CallbackFn(0),
                    error: CallbackFn(1),
                    url: PAGE.parse().unwrap(),
                    body: InvokeBody::default(),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.to_string(),
                };
                let answer = get_ipc_response(&window, request);
                let _ = sender.send(answer.map(|body| body.deserialize().unwrap()));
            }
        });
        commands
            .iter()
            .map(|_| answers.recv_timeout(Duration::from_secs(10)).unwrap())
            .collect()
    }

    /// Паника не оставляет интерфейс без ответа, а следующие команды работают.
    #[test]
    fn a_panic_inside_a_command_is_answered() {
        let crashed = serde_json::json!({ "kind": "crashed", "message": CRASHED });
        let answers = answers(&["broken", "terminal_seen", "sound", "missing"]);
        assert_eq!(answers[0], Err(crashed.clone()));
        assert_eq!(answers[1], Err(crashed));
        // Обычная команда не занимает поток окна.
        assert_eq!(answers[2], Ok(serde_json::json!(false)));
        assert_eq!(
            answers[3],
            Err(serde_json::json!("Command missing not found"))
        );
    }

    /// Асинхронная команда выполнялась бы мимо этой границы, а опечатка в списке
    /// немедленных нарушила бы порядок ввода.
    #[test]
    fn every_command_goes_through_the_guard() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
        let source: String = std::fs::read_dir(folder)
            .unwrap()
            .map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap())
            .collect();
        assert!(!source.contains("tauri::command(async)"));
        assert!(!source.contains("async fn "));
        for command in IMMEDIATE {
            let declared = format!("\npub(crate) fn {command}(");
            assert!(source.contains(&declared), "{command}");
        }
    }
}
