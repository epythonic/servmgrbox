/** Клавиши, общие для всего окна. */
import type { Platform } from "@/shared/api/window";

/** Действие каркаса, которому назначены клавиши. */
export type Shortcut = "palette" | "dock" | "scaleUp" | "scaleDown" | "scaleReset";

/** То из события клавиатуры, что нужно для разбора. */
type Keys = Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">;

/**
 * Какое действие вызвали. Буква берётся по месту клавиши (`code`), чтобы
 * сочетание работало и в русской раскладке.
 *
 * Панель сворачивает Ctrl+` на всех системах: на macOS Cmd+` переключает окна.
 *
 * В терминале Ctrl+K принадлежит оболочке: в bash она удаляет текст до конца
 * строки. Палитру там открывает Ctrl+Shift+K. На macOS вместо Ctrl стоит Cmd,
 * и спора нет.
 */
export function shortcutFor(event: Keys, platform: Platform, inTerminal: boolean): Shortcut | null {
  if (event.altKey) return null;
  const main = platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  if (event.code === "KeyK" && event.shiftKey && event.ctrlKey && !event.metaKey) return "palette";
  if (event.code === "Backquote" && event.ctrlKey && !event.metaKey && !event.shiftKey) return "dock";
  if (!main) return null;
  if (event.code === "KeyK" && !event.shiftKey) return inTerminal && platform !== "macos" ? null : "palette";
  if (event.key === "+" || event.key === "=") return "scaleUp";
  if (event.key === "-") return "scaleDown";
  return event.key === "0" ? "scaleReset" : null;
}
