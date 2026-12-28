//! Сохранённые команды.

use crate::app_state::AppState;
use crate::saved_commands::{CommandRun, SavedCommand, SavedCommandInput};
use crate::{saved_commands, AppError};
use tauri::{AppHandle, Emitter, State};

/// Сохранённые команды сервера вместе с общими для всех.
#[tauri::command]
pub(crate) fn get_saved_commands(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<SavedCommand>, AppError> {
    saved_commands::list(&state.store, &server_id)
}

/// Проверяет и сохраняет команду.
#[tauri::command]
pub(crate) fn save_saved_command(
    state: State<'_, AppState>,
    input: SavedCommandInput,
) -> Result<SavedCommand, AppError> {
    saved_commands::save(&state.store, &input)
}

/// Удаляет сохранённую команду. Идущий запуск не прерывается.
#[tauri::command]
pub(crate) fn delete_saved_command(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    saved_commands::delete(&state.store, &id)
}

/// Строка, которой ту же команду запускает терминал.
#[tauri::command]
pub(crate) fn get_terminal_command(command: String, as_root: bool) -> Result<String, AppError> {
    Ok(saved_commands::for_terminal(&command, as_root)?)
}

/// Выполняет на сервере текст команды, который видел пользователь, и отвечает,
/// чем она закончилась. Вывод по ходу приходит событием `command-output`;
/// отмена операции останавливает команду.
#[tauri::command]
pub(crate) fn run_saved_command(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: String,
    command: String,
    as_root: bool,
    operation_id: Option<String>,
) -> Result<CommandRun, AppError> {
    saved_commands::run(
        &state.store,
        &server_id,
        &command,
        as_root,
        operation_id.as_deref(),
        // Потерянное событие ничего не портит: итог принесёт весь вывод.
        &|output| {
            let _ = app.emit("command-output", output);
        },
    )
}
