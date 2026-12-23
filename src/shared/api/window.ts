/** Окно приложения: кнопки своей шапки, масштаб и система, на которой оно открыто. */
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";

/** Операционная система; от неё зависят место кнопок окна и клавиши. */
export type Platform = "macos" | "windows" | "linux";

/** Определяет систему по данным WebView. */
function detectPlatform(): Platform {
  const agent = navigator.userAgent;
  if (/mac/i.test(agent)) return "macos";
  return /win/i.test(agent) ? "windows" : "linux";
}

export const platform: Platform = detectPlatform();

/** Сворачивает окно. */
export function minimizeWindow(): Promise<void> {
  return getCurrentWindow().minimize();
}

/** Разворачивает окно или возвращает прежний размер. */
export function toggleMaximizeWindow(): Promise<void> {
  return getCurrentWindow().toggleMaximize();
}

/** Закрывает окно, а с ним и приложение. Перед этим срабатывает `onCloseRequested`. */
export function closeWindow(): Promise<void> {
  return getCurrentWindow().close();
}

/**
 * Спрашивает разрешения перед закрытием окна: кнопкой своей шапки, системной
 * кнопкой или клавишами. `mayClose` отвечает `false`, и окно остаётся.
 */
export async function onCloseRequested(mayClose: () => Promise<boolean>): Promise<void> {
  await getCurrentWindow().onCloseRequested(async (event) => {
    if (!(await mayClose())) event.preventDefault();
  });
}

/** Меняет масштаб всего окна; `percent` — в процентах, 100 — обычный. */
export function setZoom(percent: number): Promise<void> {
  return getCurrentWebview().setZoom(percent / 100);
}
