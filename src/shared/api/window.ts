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
 * кнопкой, клавишами или просьбой системы завершиться. `mayClose` узнаёт,
 * завершает ли приложение сама система, и отвечает `false`, если окно остаётся:
 * начатый выход из системы тогда отменяется. Её спрашивают на каждую просьбу, даже
 * если на прошлую она ещё не ответила.
 */
export async function onCloseRequested(mayClose: (bySystem: boolean) => Promise<boolean>): Promise<void> {
  await getCurrentWindow().onCloseRequested(async (event) => {
    // Без этого слова бэкенд решил бы, что интерфейс завис, и завершил бы приложение без вопроса.
    const bySystem = await invoke<boolean>("note_quit_question").catch(() => false);
    if (await mayClose(bySystem).catch(() => false)) return;
    event.preventDefault();
    await releaseSystem();
  });
}

/**
 * Говорит системе, что приложение пока не завершается. Пока она ждёт ответа, новых
 * просьб, даже о выключении, она не передаёт. Согласие ответа не требует: окно
 * закроется само.
 */
export async function releaseSystem(): Promise<void> {
  await invoke("refuse_quit").catch(() => undefined);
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
