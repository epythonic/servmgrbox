/** Окно приложения: кнопки своей шапки, масштаб и система, на которой оно открыто. */
import { invoke } from "@tauri-apps/api/core";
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
 * кнопкой, клавишами или просьбой системы завершиться. `mayClose` отвечает
 * `false`, и окно остаётся, а начатый выход из системы отменяется. Пока ответа
 * нет, новая просьба второго вопроса не задаёт.
 */
export async function onCloseRequested(mayClose: () => Promise<boolean>): Promise<void> {
  let asked: Promise<boolean> | null = null;
  await getCurrentWindow().onCloseRequested(async (event) => {
    // Без этого слова бэкенд решил бы, что интерфейс завис, и завершил бы приложение без вопроса.
    void invoke("note_quit_question").catch(() => undefined);
    asked ??= mayClose().catch(() => false).finally(() => { asked = null; });
    if (await asked) return;
    event.preventDefault();
    await invoke("refuse_quit").catch(() => undefined);
  });
}

/**
 * Сообщает, занимает ли окно весь экран: сразу и после каждой перемены
 * размера. Отдельного события у Tauri нет, но размер в конце перехода меняется
 * всегда. Возвращает отписку.
 */
export async function watchFullscreen(changed: (fullscreen: boolean) => void): Promise<() => void> {
  const appWindow = getCurrentWindow();
  let asked = 0;
  /** Спрашивает окно. Пока его тянут за край, вопросов много: ответ на прежний не важен. */
  const read = async (): Promise<void> => {
    asked += 1;
    const question = asked;
    const fullscreen = await appWindow.isFullscreen();
    if (question === asked) changed(fullscreen);
  };
  const stop = await appWindow.onResized(() => { void read().catch(() => undefined); });
  await read();
  return stop;
}

/**
 * Подписывает пункт «Завершить» в меню приложения на языке интерфейса. Меню
 * есть только в macOS; в остальных системах вызов ничего не меняет.
 */
export function setQuitLabel(label: string): Promise<void> {
  return invoke("set_quit_label", { label });
}

/** Меняет масштаб всего окна; `percent` — в процентах, 100 — обычный. */
export function setZoom(percent: number): Promise<void> {
  return getCurrentWebview().setZoom(percent / 100);
}
