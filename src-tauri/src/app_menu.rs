//! Меню приложения на macOS и вопрос перед завершением.
//!
//! Меню повторяет стандартное, кроме пункта «Завершить»: стандартный завершает
//! программу сразу, не спрашивая окно, и действие, которое идёт на сервере,
//! обрывалось бы без предупреждения.

use crate::quit_request;
use std::time::Duration;
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem as Standard, Submenu};
use tauri::{App, AppHandle, Manager, Result, Wry};

/// Идентификатор пункта меню «Завершить».
const QUIT_ITEM: &str = "quit";
/// Сколько ждать, пока интерфейс отзовётся на просьбу системы завершиться.
const QUIT_PATIENCE: Duration = Duration::from_secs(10);

/// Пункт меню «Завершить»: интерфейс подписывает его на своём языке.
struct QuitItem(MenuItem<Wry>);

/// Ставит меню и начинает отвечать на просьбы системы завершиться.
pub(crate) fn install(app: &App) -> Result<()> {
    let handle = app.handle();
    let name = &handle.package_info().name;
    let quit = MenuItem::with_id(
        handle,
        QUIT_ITEM,
        format!("Quit {name}"),
        true,
        Some("CmdOrCtrl+Q"),
    )?;
    let menus = [
        application_menu(handle, name, &quit)?,
        edit_menu(handle)?,
        window_menu(handle)?,
    ];
    app.set_menu(Menu::with_items(
        handle,
        &menus.each_ref().map(|menu| menu as &dyn IsMenuItem<Wry>),
    )?)?;
    app.manage(QuitItem(quit));
    app.on_menu_event(|app, event| {
        if event.id().as_ref() == QUIT_ITEM {
            close_window(app);
        }
    });
    let asked = handle.clone();
    if !quit_request::install(move || ask_before_quit(&asked)) {
        eprintln!("The system will not ask before it ends the app");
    }
    Ok(())
}

/// Меню с именем приложения.
fn application_menu(handle: &AppHandle, name: &str, quit: &MenuItem<Wry>) -> Result<Submenu<Wry>> {
    Submenu::with_items(
        handle,
        name,
        true,
        &[
            &Standard::about(handle, None, None)?,
            &Standard::separator(handle)?,
            &Standard::services(handle, None)?,
            &Standard::separator(handle)?,
            &Standard::hide(handle, None)?,
            &Standard::hide_others(handle, None)?,
            &Standard::show_all(handle, None)?,
            &Standard::separator(handle)?,
            quit,
        ],
    )
}

/// Меню правки: без него в окне не работают Cmd+C, Cmd+V и Cmd+Z.
fn edit_menu(handle: &AppHandle) -> Result<Submenu<Wry>> {
    Submenu::with_items(
        handle,
        "Edit",
        true,
        &[
            &Standard::undo(handle, None)?,
            &Standard::redo(handle, None)?,
            &Standard::separator(handle)?,
            &Standard::cut(handle, None)?,
            &Standard::copy(handle, None)?,
            &Standard::paste(handle, None)?,
            &Standard::select_all(handle, None)?,
        ],
    )
}

/// Меню окна.
fn window_menu(handle: &AppHandle) -> Result<Submenu<Wry>> {
    Submenu::with_items(
        handle,
        "Window",
        true,
        &[
            &Standard::minimize(handle, None)?,
            &Standard::maximize(handle, None)?,
            &Standard::fullscreen(handle, None)?,
            &Standard::separator(handle)?,
            &Standard::close_window(handle, None)?,
        ],
    )
}

/// Просит окно закрыться. Оно получает обычный запрос и может отказать, поэтому
/// интерфейс успевает задать вопрос. Без окна спрашивать некому.
fn close_window(app: &AppHandle) {
    match app.get_webview_window("main") {
        Some(window) => {
            let _ = window.close();
        }
        None => app.exit(0),
    }
}

/// Показывает окно и просит его закрыться: вопрос задаст интерфейс. Если он не
/// отзывается, приложение завершается без вопроса.
fn ask_before_quit(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        app.exit(0);
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    let _ = window.close();
    let (app, asked) = (app.clone(), quit_request::number());
    std::thread::spawn(move || {
        std::thread::sleep(QUIT_PATIENCE);
        let _ = app.run_on_main_thread(move || quit_request::give_up(asked));
    });
}

/// Подписывает пункт «Завершить» на языке интерфейса.
pub(crate) fn set_quit_label(app: &AppHandle, label: String) -> Result<()> {
    match app.try_state::<QuitItem>() {
        Some(item) => item.0.set_text(label),
        None => Ok(()),
    }
}
