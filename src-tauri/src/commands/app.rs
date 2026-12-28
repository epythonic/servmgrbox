//! Запуск приложения, вкладки, настройки вида и завершение.

#[cfg(target_os = "macos")]
use crate::app_menu;
use crate::app_state::{AppState, StartupStatus};
#[cfg(target_os = "macos")]
use crate::quit_request;
use crate::storage::StartupError;
use crate::workspace::{AppSettings, WorkspaceState};
use crate::{workspace, AppError};
use tauri::{AppHandle, State};

/// Первая команда интерфейса: можно ли работать дальше. Если вернулась ошибка,
/// состояния приложения нет, и другие команды вызывать нельзя.
#[tauri::command]
pub(crate) fn get_startup_error(status: State<'_, StartupStatus>) -> Option<StartupError> {
    status.0.clone()
}

/// Вкладки, открытые в прошлый раз.
#[tauri::command]
pub(crate) fn get_workspace(state: State<'_, AppState>) -> Result<WorkspaceState, AppError> {
    workspace::load(&state.store)
}

/// Сохраняет открытые вкладки, заменяя прежние.
#[tauri::command]
pub(crate) fn save_workspace(
    state: State<'_, AppState>,
    workspace: WorkspaceState,
) -> Result<(), AppError> {
    workspace::save(&state.store, &workspace)
}

/// Настройки вида: язык, тема, масштаб, дерево.
#[tauri::command]
pub(crate) fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, AppError> {
    workspace::load_settings(&state.store)
}

/// Сохраняет настройки вида, заменяя прежние.
#[tauri::command]
pub(crate) fn save_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<(), AppError> {
    workspace::save_settings(&state.store, &settings)
}

/// Интерфейс узнал о просьбе закрыться и ответит на неё сам. `true` — закрыться
/// велит система: выход из неё, перезагрузка или выключение. Различает это только
/// macOS.
#[tauri::command]
pub(crate) fn note_quit_question() -> bool {
    #[cfg(target_os = "macos")]
    let by_system = quit_request::heard();
    #[cfg(not(target_os = "macos"))]
    let by_system = false;
    by_system
}

/// Говорит системе, что приложение пока не завершается: пользователь отказался
/// или ещё думает над вопросом, который задал себе сам. Если она ни о чём не
/// просила, команда ничего не делает. Согласие отдельной команды не требует: о нём
/// говорит закрытое окно.
#[tauri::command]
pub(crate) fn refuse_quit(app: AppHandle) -> Result<(), AppError> {
    #[cfg(target_os = "macos")]
    app.run_on_main_thread(|| quit_request::answer(false))
        .map_err(|error| error.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let _ = app;
    Ok(())
}

/// Подписывает пункт меню «Завершить» на языке интерфейса. Меню приложения
/// есть только в macOS; в остальных системах команда ничего не делает.
#[tauri::command]
pub(crate) fn set_quit_label(app: AppHandle, label: String) -> Result<(), AppError> {
    #[cfg(target_os = "macos")]
    app_menu::set_quit_label(&app, label).map_err(|error| error.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let _ = (app, label);
    Ok(())
}
