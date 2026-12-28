//! Команды, которые вызывает интерфейс, по разделам.
//!
//! Команда тонкая: переводит аргументы, вызывает функцию раздела и отдаёт её ответ.
//! Она никогда не `async`: такая прошла бы мимо `command_guard.rs`. Новая
//! дописывается в список в `lib.rs`; это проверяет тест.

pub(crate) mod accounts;
pub(crate) mod app;
pub(crate) mod authorized_keys;
pub(crate) mod cleanup;
pub(crate) mod compose;
pub(crate) mod connection;
pub(crate) mod containers;
pub(crate) mod credentials;
pub(crate) mod cron_jobs;
pub(crate) mod disk;
pub(crate) mod files;
pub(crate) mod firewall;
pub(crate) mod inventory;
pub(crate) mod key_login;
pub(crate) mod logs;
pub(crate) mod overview;
pub(crate) mod packages;
pub(crate) mod power;
pub(crate) mod processes;
pub(crate) mod saved_commands;
pub(crate) mod security;
pub(crate) mod servers;
pub(crate) mod services;
pub(crate) mod sockets;
pub(crate) mod terminal;
pub(crate) mod tunnels;

use crate::app_state::AppState;
use crate::server_call::ServerCall;
use tauri::ipc::{CommandArg, CommandItem, InvokeError};
use tauri::{Runtime, State};

/// Обращение к серверу из запроса интерфейса: сервер и операция названы в полях
/// `serverId` и `operationId`, данные приложения берутся у окна.
impl<'de, R: Runtime> CommandArg<'de, R> for ServerCall {
    fn from_command(command: CommandItem<'de, R>) -> Result<Self, InvokeError> {
        let field = |key| CommandItem {
            key,
            plugin: command.plugin,
            name: command.name,
            message: command.message,
            acl: command.acl,
        };
        let state = State::<AppState>::from_command(field("state"))?;
        Ok(Self {
            store: state.store.clone(),
            server_id: String::from_command(field("serverId"))?,
            operation_id: Option::from_command(field("operationId"))?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::collections::BTreeSet;
    use std::path::Path;
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    use tauri::webview::InvokeRequest;

    /// Говорит, что прочитано из запроса.
    #[tauri::command]
    fn repeat(call: ServerCall, path: String) -> Value {
        json!([call.server_id, call.operation_id, path])
    }

    /// Сервер и операция берутся из полей запроса, как и остальные аргументы.
    /// Операции может не быть, а без сервера запрос отклонён.
    #[test]
    fn a_command_reads_the_call_from_the_request() {
        let folder = std::env::temp_dir().join(format!("servmgrbox-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let app = mock_builder()
            .manage(AppState::open(&folder).unwrap_or_else(|_| panic!("no data")))
            .invoke_handler(tauri::generate_handler![repeat])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let answer = |body: Value| {
            let request = InvokeRequest {
                cmd: "repeat".to_string(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: crate::command_guard::tests::PAGE.parse().unwrap(),
                body: InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            };
            get_ipc_response(&window, request).map(|body| body.deserialize::<Value>().unwrap())
        };
        assert_eq!(
            answer(json!({ "serverId": "s1", "path": "/srv", "operationId": "7" })),
            Ok(json!(["s1", "7", "/srv"]))
        );
        assert_eq!(
            answer(json!({ "serverId": "s1", "path": "/srv" })),
            Ok(json!(["s1", null, "/srv"]))
        );
        assert!(answer(json!({ "path": "/srv" })).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Каждая команда из `commands/` внесена в список окна, и лишних там нет.
    #[test]
    fn every_command_is_registered() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
        let mut written = BTreeSet::new();
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let module = path.file_stem().unwrap().to_str().unwrap().to_string();
            let source = std::fs::read_to_string(&path).unwrap();
            for command in source.split("#[tauri::command]\n").skip(1) {
                let name = command
                    .strip_prefix("pub(crate) fn ")
                    .and_then(|rest| rest.split('(').next())
                    .unwrap_or_else(|| panic!("an unexpected command in {module}"));
                written.insert(format!("commands::{module}::{name}"));
            }
        }
        let list = include_str!("lib.rs")
            .split_once("generate_handler![")
            .and_then(|(_, rest)| rest.split_once(']'))
            .unwrap()
            .0;
        let registered: Vec<String> = list
            .split(',')
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(registered.iter().cloned().collect::<BTreeSet<_>>(), written);
        assert_eq!(registered.len(), written.len(), "a command is named twice");
    }
}
