/** Команды бэкенда, которые вызывает каркас. Команды серверов пока вызывает только старый код. */
import { invoke } from "@tauri-apps/api/core";
import type { AppSettings, StartupError, WorkspaceState } from "./models";

/**
 * Удалось ли приложению открыть свои данные. Вызывается первой: если вернулась
 * ошибка, остальные команды не работают.
 */
export function getStartupError(): Promise<StartupError | null> {
  return invoke("get_startup_error");
}

/** Вкладки, открытые в прошлый раз. */
export function getWorkspace(): Promise<WorkspaceState> {
  return invoke("get_workspace");
}

/** Сохраняет вкладки, заменяя прежние. */
export function saveWorkspace(workspace: WorkspaceState): Promise<void> {
  return invoke("save_workspace", { workspace });
}

/** Настройки вида. */
export function getSettings(): Promise<AppSettings> {
  return invoke("get_settings");
}

/** Сохраняет настройки вида, заменяя прежние. */
export function saveSettings(settings: AppSettings): Promise<void> {
  return invoke("save_settings", { settings });
}
