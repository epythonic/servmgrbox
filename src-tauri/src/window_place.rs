//! Размер и место окна при запуске: оно не больше рабочей области экрана и
//! стоит по её середине.

use tauri::{
    Manager, Monitor, PhysicalPosition, PhysicalRect, PhysicalSize, Runtime, WebviewWindow,
};

/// Ставит ещё скрытое окно на место.
///
/// Нужный размер берётся из настроек, а не у самого окна: в Linux GTK до показа
/// отвечает на вопрос о размере заглушкой, и окно сжалось бы до наименьшего.
pub(crate) fn place<R: Runtime>(window: &WebviewWindow<R>) {
    let Some(monitor) = monitor_of(window) else {
        return;
    };
    let windows = &window.app_handle().config().app.windows;
    let Some(config) = windows.iter().find(|config| config.label == window.label()) else {
        return;
    };
    let wanted = tauri::LogicalSize::new(config.width, config.height)
        .to_physical::<u32>(monitor.scale_factor());
    let (position, size) = fit(wanted, *monitor.work_area());
    if size != wanted {
        let _ = window.set_size(size);
    }
    let _ = window.set_position(position);
}

/// Экран, на котором откроется окно: свой, главный или первый из имеющихся.
fn monitor_of<R: Runtime>(window: &WebviewWindow<R>) -> Option<Monitor> {
    let first = || window.available_monitors().ok()?.into_iter().next();
    window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(first)
}

/// Место и размер окна, которое помещается в рабочую область.
fn fit(
    wanted: PhysicalSize<u32>,
    area: PhysicalRect<i32, u32>,
) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
    let size = PhysicalSize::new(
        wanted.width.min(area.size.width).max(1),
        wanted.height.min(area.size.height).max(1),
    );
    let middle = |start: i32, room: u32, taken: u32| {
        start.saturating_add_unsigned(room.saturating_sub(taken) / 2)
    };
    let position = PhysicalPosition::new(
        middle(area.position.x, area.size.width, size.width),
        middle(area.position.y, area.size.height, size.height),
    );
    (position, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Окно стоит посередине рабочей области, в том числе на экране левее
    /// главного, а большее неё ужимается и не уходит за край.
    #[test]
    fn a_window_stays_inside_the_work_area() {
        let area = |x, y, width, height| PhysicalRect {
            position: PhysicalPosition::new(x, y),
            size: PhysicalSize::new(width, height),
        };
        for (wanted, area, place) in [
            ((1200, 780), area(0, 25, 1400, 875), (100, 72, 1200, 780)),
            (
                (1200, 780),
                area(-1920, 0, 1920, 1080),
                (-1560, 150, 1200, 780),
            ),
            ((1200, 780), area(0, 0, 1024, 600), (0, 0, 1024, 600)),
            ((1200, 780), area(0, 0, 0, 0), (0, 0, 1, 1)),
        ] {
            let (position, size) = fit(PhysicalSize::new(wanted.0, wanted.1), area);
            assert_eq!((position.x, position.y, size.width, size.height), place);
        }
    }
}
