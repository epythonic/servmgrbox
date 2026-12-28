/** Команды бэкенда о самом приложении: запуск, вкладки, настройки вида. */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AppSettings, HiddenProblem, InventoryRecord, ProblemLevel, SavedSummary, ServerMessage, ServerSummary, StartupError, SummaryAddress, VisitRecord, WorkspaceState } from "./models";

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

/** Проблемы, которые пользователь скрыл, на всех серверах. */
export function getHiddenProblems(): Promise<HiddenProblem[]> {
  return invoke("get_hidden_problems");
}

/** Скрывает проблему с этим уровнем; `null` забывает, что она скрыта. */
export function setHiddenProblem(serverId: string, problem: string, level: ProblemLevel | null): Promise<void> {
  return invoke("set_hidden_problem", { serverId, problem, level });
}

/** Сохранённые сообщения о серверах, новые впереди. */
export function getServerMessages(): Promise<ServerMessage[]> {
  return invoke("get_server_messages");
}

/** Записывает новое сообщение. `address` — откуда оно пришло: за другим адресом может быть другая машина; `null` у общего. */
export function addServerMessage(message: ServerMessage, address: SummaryAddress | null): Promise<void> {
  return invoke("add_server_message", { message, address });
}

/** Меняет записанное сообщение; стёртое не возвращает. */
export function changeServerMessage(message: ServerMessage): Promise<void> {
  return invoke("change_server_message", { message });
}

/** Удаляет все сообщения. */
export function clearServerMessages(): Promise<void> {
  return invoke("clear_server_messages");
}

/** Просит слать толчки, по которым серверы проверяются при невидимом окне, или больше не слать. */
export function setWatchPulse(active: boolean): Promise<void> {
  return invoke("set_watch_pulse", { active });
}

/** Сообщает о каждом толчке. Возвращает функцию отписки. */
export function onWatchPulse(handler: () => void): Promise<() => void> {
  return listen("watch-pulse", handler);
}

/** Последнее известное о состоянии серверов. */
export function getServerSummaries(): Promise<SavedSummary[]> {
  return invoke("get_server_summaries");
}

/** Опись всех серверов, какой её прочитали в последний раз. */
export function getInventory(): Promise<InventoryRecord[]> {
  return invoke("get_inventory");
}

/** Последние неудачные визиты обхода. */
export function getServerVisits(): Promise<VisitRecord[]> {
  return invoke("get_server_visits");
}

/** Запоминает сводку. Если сервер уже на другом адресе, бэкенд её не записывает. */
export function saveServerSummary(serverId: string, address: SummaryAddress, summary: ServerSummary): Promise<void> {
  return invoke("save_server_summary", { serverId, address, summary });
}
