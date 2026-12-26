/** Слежение за журналами: строки и конец приходят событиями, а начинается оно как операция. */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { LogFiles, LogOutput, LogRequest, LogStreamClosed, LogStreamStarted } from "./models";
import { runOperation } from "./operations";

/** Что открыть. */
export interface LogLaunch {
  /** Идентификатор слежения, выбранный интерфейсом: строки приходят раньше ответа. */
  sessionId: string;
  serverId: string;
  log: LogRequest;
}

/** Начинает следить за журналом. `slot` — место, в котором идёт не больше одного начала. */
export function startLogStream(request: LogLaunch, slot: string): Promise<LogStreamStarted> {
  return runOperation("start_log_stream", { request }, { slot, background: true });
}

/** Сообщает, что прошлые строки показаны: следующие ждут этого. */
export function confirmLogOutput(sessionId: string): void {
  void invoke("log_stream_shown", { sessionId }).catch(() => undefined);
}

/** Заканчивает слежение. Уже законченное — не ошибка. */
export function closeLogStream(sessionId: string): void {
  void invoke("close_log_stream", { sessionId }).catch(() => undefined);
}

/** Файлы журналов сервера, свежие первыми. */
export function readLogFiles(serverId: string, slot: string): Promise<LogFiles> {
  return runOperation("get_log_files", { serverId }, { slot, background: true });
}

/** Сообщает о строках всех журналов. */
export async function onLogOutput(handler: (output: LogOutput) => void): Promise<void> {
  await listen<LogOutput>("log-stream-output", ({ payload }) => { handler(payload); });
}

/** Сообщает о конце каждого слежения. */
export async function onLogClosed(handler: (closed: LogStreamClosed) => void): Promise<void> {
  await listen<LogStreamClosed>("log-stream-closed", ({ payload }) => { handler(payload); });
}
