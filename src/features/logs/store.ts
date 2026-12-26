/**
 * Журналы нижней панели: за чем следит каждая вкладка и что она получила. Строки
 * копятся и тогда, когда на вкладку не смотрят или показ остановлен.
 */
import { defineStore } from "pinia";
import { shallowRef } from "vue";
import { closeLogStream, confirmLogOutput, onLogClosed, onLogOutput, startLogStream } from "@/shared/api/logs";
import type { LogLevel, LogPeriod, LogSource, LogStreamStarted, SessionEnd } from "@/shared/api/models";
import { cancelRead } from "@/shared/api/operations";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { LogLines, type LogRow } from "./lines";

/** Сколько последних строк можно запросить. */
export const lineCounts = [100, 300, 1000, 5000] as const;

/** Журнал вкладки. */
export interface LogView {
  id: string;
  serverId: string;
  source: LogSource;
  /** Сколько последних строк показать до новых. */
  lines: number;
  since: LogPeriod | null;
  level: LogLevel | null;
  state: "opening" | "live" | "ended" | "refused";
  /** Что показано на самом деле; `null`, пока слежение ни разу не началось. */
  started: LogStreamStarted | null;
  /** Чем закончилось; `null`, пока идёт. */
  end: SessionEnd | null;
  /** Почему не открылось; `null`, если открылось. */
  failure: unknown;
  /** Показанные строки. */
  rows: readonly LogRow[];
  /** Показ остановлен. */
  paused: boolean;
  /** Сколько строк пришло после остановки показа. */
  waiting: number;
  query: string;
}

/** То, от чего зависит, какие строки пришлёт сервер. */
export type LogChoice = Pick<LogView, "source" | "lines" | "since" | "level">;

export const useLogs = defineStore("logs", () => {
  const views = shallowRef<ReadonlyMap<string, LogView>>(new Map());
  /** Полученные строки каждой вкладки. */
  const received = new Map<string, LogLines>();
  /** Сколько строк было получено, когда показ остановили. */
  const pausedAt = new Map<string, number>();
  /** Нынешнее слежение каждой вкладки. */
  const sessions = new Map<string, string>();

  /** Ячейка, в которой открывается журнал вкладки. */
  const slotOf = (id: string): string => `log:${id}`;

  /** Журнал вкладки. */
  function viewOf(id: string): LogView | null {
    return views.value.get(id) ?? null;
  }

  /** Меняет журнал вкладки, если вкладка ещё есть. */
  function patch(id: string, change: Partial<LogView>): void {
    const view = views.value.get(id);
    if (view) views.value = new Map(views.value).set(id, { ...view, ...change });
  }

  /** Вкладка, которой принадлежит слежение; прежнее слежение вкладки ей уже не принадлежит. */
  function ownerOf(sessionId: string): string | null {
    for (const [id, current] of sessions) if (current === sessionId) return id;
    return null;
  }

  /** Показывает полученное, а при остановленном показе — сколько строк ждёт. */
  function show(id: string): void {
    const lines = received.get(id);
    const view = views.value.get(id);
    if (!lines || !view) return;
    if (view.paused) patch(id, { waiting: lines.received - (pausedAt.get(id) ?? 0) });
    else patch(id, { rows: lines.rows(), waiting: 0 });
  }

  /** Бросает нынешнее слежение вкладки: его строки больше не нужны. */
  function abandon(id: string): void {
    const sessionId = sessions.get(id);
    sessions.delete(id);
    cancelRead(slotOf(id));
    if (sessionId) closeLogStream(sessionId);
  }

  /** Начинает следить за журналом вкладки заново. */
  async function follow(id: string): Promise<void> {
    const view = views.value.get(id);
    if (!view) return;
    abandon(id);
    const sessionId = crypto.randomUUID();
    sessions.set(id, sessionId);
    patch(id, { state: "opening", end: null, failure: null });
    const { serverId, source, lines, since, level } = view;
    /** Нужно ли ещё это слежение: могли закрыть вкладку или выбрать другой журнал. */
    const wanted = (): boolean => sessions.get(id) === sessionId;
    try {
      const started = await startLogStream({ sessionId, serverId, log: { source, lines, since, level } }, slotOf(id));
      if (!wanted()) closeLogStream(sessionId);
      // Журнал остановленного контейнера мог закончиться раньше, чем пришёл ответ.
      else patch(id, { started, ...(viewOf(id)?.state === "opening" ? { state: "live" } : {}) });
    } catch (error) {
      if (!wanted()) return;
      sessions.delete(id);
      patch(id, { state: "refused", failure: error instanceof OperationCancelledError ? null : error });
    }
  }

  /** Заводит журнал вкладки и начинает следить за ним. */
  function add(id: string, serverId: string, source: LogSource): void {
    received.set(id, new LogLines());
    views.value = new Map(views.value).set(id, {
      id, serverId, source, lines: 300, since: null, level: null,
      state: "opening", started: null, end: null, failure: null, rows: [], paused: false, waiting: 0, query: "",
    });
    void follow(id);
  }

  /** Выбирает другой журнал или его часть: прежние строки к нему не относятся. */
  function choose(id: string, choice: Partial<LogChoice>): void {
    const view = views.value.get(id);
    if (!view) return;
    // Время и уровень прежнего источника новому могут ничего не значить.
    const reset = choice.source ? { since: null, level: null, started: null, query: "" } : {};
    received.set(id, new LogLines());
    patch(id, { ...reset, ...choice, rows: [], paused: false, waiting: 0 });
    void follow(id);
  }

  /** Продолжает слежение после конца; прежние строки остаются, а место стыка отмечено. */
  function resume(id: string): void {
    received.get(id)?.resume();
    show(id);
    void follow(id);
  }

  /** Останавливает показ или показывает всё, что накопилось. Слежение идёт в обоих случаях. */
  function setPaused(id: string, paused: boolean): void {
    pausedAt.set(id, received.get(id)?.received ?? 0);
    patch(id, { paused });
    show(id);
  }

  /** Убирает полученные строки с экрана. */
  function clear(id: string): void {
    received.get(id)?.clear();
    pausedAt.set(id, received.get(id)?.received ?? 0);
    patch(id, { rows: [], waiting: 0 });
  }

  /** Меняет искомое. */
  function search(id: string, query: string): void {
    patch(id, { query });
  }

  /** Закрывает журнал вместе с вкладкой. */
  function close(id: string): void {
    abandon(id);
    received.delete(id);
    pausedAt.delete(id);
    const next = new Map(views.value);
    next.delete(id);
    views.value = next;
  }

  /** Начинает слушать журналы. Вызывается один раз при запуске. */
  async function watch(): Promise<void> {
    await onLogOutput(({ sessionId, text, dropped }) => {
      const id = ownerOf(sessionId);
      if (id !== null) {
        received.get(id)?.append(text, dropped);
        show(id);
      }
      confirmLogOutput(sessionId);
    });
    await onLogClosed(({ sessionId, end }) => {
      const id = ownerOf(sessionId);
      if (id === null) return;
      sessions.delete(id);
      patch(id, { state: "ended", end });
    });
  }

  return { views, viewOf, add, choose, resume, setPaused, clear, search, close, watch };
});
