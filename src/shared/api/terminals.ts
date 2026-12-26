/**
 * Терминалы: открытие идёт как операция, а ввод, размер и подтверждения — нет:
 * их десятки в секунду, и ждать в очереди им нельзя. Вопрос о том, что работает в
 * терминале, тоже идёт мимо очереди: ответ нужен раньше, чем закончится чужое
 * действие, а спрашивает он по соединению самого терминала, и помешать никому не
 * может. Вывод и конец приходят событиями.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { TerminalClosed, TerminalJob, TerminalOutput, TerminalStarted } from "./models";
import { runOperation } from "./operations";

/** Что открыть. */
export interface TerminalLaunch {
  /** Идентификатор сеанса, выбранный интерфейсом: вывод приходит раньше ответа. */
  sessionId: string;
  serverId: string;
  cols: number;
  rows: number;
  /** Команда вместо оболочки. */
  command: string | null;
}

/** Открывает терминал. `slot` — место, в котором открывается не больше одного. */
export function startTerminal(request: TerminalLaunch, slot: string): Promise<TerminalStarted> {
  return runOperation("start_terminal", { request }, { slot, background: true });
}

/** Отправляет ввод программе. */
export function sendInput(sessionId: string, data: string): Promise<void> {
  return invoke("terminal_input", { sessionId, data });
}

/** Сообщает программе новый размер экрана. */
export function resizeTerminal(sessionId: string, cols: number, rows: number): Promise<void> {
  return invoke("terminal_resize", { request: { sessionId, cols, rows } });
}

/** Сообщает, что столько байт вывода показано: без этого сервер перестанет их отдавать. */
export function confirmOutput(sessionId: string, size: number): void {
  void invoke("terminal_seen", { sessionId, size }).catch(() => undefined);
}

/** Что сейчас работает в терминале. Отвечает не позже чем через две секунды. */
export function readTerminalJob(sessionId: string): Promise<TerminalJob> {
  return invoke("get_terminal_job", { sessionId });
}

/** Закрывает терминал вместе с тем, что в нём работает. Уже закрытый — не ошибка. */
export function closeTerminal(sessionId: string): void {
  void invoke("close_terminal", { sessionId }).catch(() => undefined);
}

/** Сообщает о выводе всех терминалов. */
export async function onTerminalOutput(handler: (output: TerminalOutput) => void): Promise<void> {
  await listen<TerminalOutput>("terminal-output", ({ payload }) => { handler(payload); });
}

/** Сообщает о конце каждого терминала. */
export async function onTerminalClosed(handler: (closed: TerminalClosed) => void): Promise<void> {
  await listen<TerminalClosed>("terminal-closed", ({ payload }) => { handler(payload); });
}
