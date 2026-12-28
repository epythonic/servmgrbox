/**
 * Терминалы нижней панели: что с каждым происходит и куда идёт его вывод. Текст
 * хранит сам терминал на экране (`TerminalPane.vue`), а он живёт столько же,
 * сколько вкладка.
 *
 * У вкладки терминала за её жизнь бывает несколько сеансов: после конца в ней же
 * открывают новую оболочку.
 */
import { defineStore } from "pinia";
import { shallowRef } from "vue";
import type { ScreenSize, SessionEnd } from "@/shared/api/models";
import { cancelRead } from "@/shared/api/operations";
import { closeTerminal, confirmOutput, onTerminalClosed, onTerminalOutput, readTerminalJob, resizeTerminal, sendInput, startTerminal } from "@/shared/api/terminals";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { isTerminalFailure } from "@/shared/lib/terminal-failure";

/** Что запустить во вкладке. */
export interface TerminalWish {
  serverId: string;
  /** Имя команды или контейнера; `null` — обычная оболочка. */
  title: string | null;
  /** Команда вместо оболочки. */
  command: string | null;
  /** Команду написал пользователь: заново её запускают там, где о ней спросят. */
  once: boolean;
}

/** Терминал вкладки. */
export interface TerminalView extends TerminalWish {
  id: string;
  /** Номер среди терминалов сервера: им различаются одинаковые вкладки. */
  number: number;
  /** `new` — ждёт места на экране, чтобы узнать свой размер. */
  state: "new" | "opening" | "open" | "ended" | "refused";
  /** Чем закончился; `null`, пока работает. */
  end: SessionEnd | null;
  /** Почему не открылся; `null`, если открылся. */
  failure: unknown;
  /** Программа не читает ввод, и последний набор пропал. */
  inputLost: boolean;
}

/** Терминал, закрытие которого что-то оборвёт. */
export interface BusyTerminal {
  id: string;
  serverId: string;
  /** Что в нём работает; `null` — узнать не удалось. */
  program: string | null;
}

/** Показывает порцию вывода и вызывает `shown`, когда она разобрана. */
type Sink = (data: string, shown: () => void) => void;

export const useTerminals = defineStore("terminals", () => {
  const views = shallowRef<ReadonlyMap<string, TerminalView>>(new Map());
  /** Терминалы на экране: туда идёт вывод. */
  const sinks = new Map<string, Sink>();
  /** Нынешний сеанс каждой вкладки. */
  const sessions = new Map<string, string>();
  /** Последний размер экрана каждой вкладки. */
  const sizes = new Map<string, ScreenSize>();
  /** Конец очереди ввода каждого сеанса: порции не должны обогнать друг друга. */
  const inputs = new Map<string, Promise<void>>();

  /** Ячейка, в которой открывается терминал вкладки. */
  const slotOf = (id: string): string => `terminal:${id}`;

  /** Терминал вкладки. */
  function viewOf(id: string): TerminalView | null {
    return views.value.get(id) ?? null;
  }

  /** Меняет терминал вкладки, если вкладка ещё есть. */
  function patch(id: string, change: Partial<TerminalView>): void {
    const view = views.value.get(id);
    if (view) views.value = new Map(views.value).set(id, { ...view, ...change });
  }

  /** Вкладка, которой принадлежит сеанс; прежний сеанс вкладки ей уже не принадлежит. */
  function ownerOf(sessionId: string): string | null {
    for (const [id, current] of sessions) if (current === sessionId) return id;
    return null;
  }

  /** Заводит терминал вкладки. Открывается он, когда получит место на экране. */
  function add(id: string, wish: TerminalWish): void {
    const taken = [...views.value.values()].filter(({ serverId, command }) => serverId === wish.serverId && command === null).map(({ number }) => number);
    const number = Math.max(0, ...taken) + 1;
    views.value = new Map(views.value).set(id, { ...wish, id, number, state: "new", end: null, failure: null, inputLost: false });
  }

  /** Отдаёт вывод вкладки терминалу на экране; возвращает, как от этого отказаться. */
  function attach(id: string, sink: Sink): () => void {
    sinks.set(id, sink);
    return () => { if (sinks.get(id) === sink) sinks.delete(id); };
  }

  /** Открывает оболочку или команду вкладки. Работающую не трогает. */
  async function start(id: string, cols: number, rows: number): Promise<void> {
    const view = views.value.get(id);
    if (!view || view.state === "opening" || view.state === "open") return;
    const sessionId = crypto.randomUUID();
    sessions.set(id, sessionId);
    sizes.set(id, { cols, rows });
    patch(id, { state: "opening", end: null, failure: null, inputLost: false });
    /** Нужен ли ещё этот сеанс: вкладку могли закрыть. */
    const wanted = (): boolean => sessions.get(id) === sessionId;
    try {
      await startTerminal({ sessionId, serverId: view.serverId, size: { cols, rows }, command: view.command }, slotOf(id));
      if (!wanted()) {
        closeTerminal(sessionId);
        return;
      }
      // Команда могла закончиться раньше, чем пришёл ответ о её начале.
      if (viewOf(id)?.state !== "opening") return;
      patch(id, { state: "open" });
      // Пока терминал открывался, сообщать новый размер было некому.
      const size = sizes.get(id);
      if (size && (size.cols !== cols || size.rows !== rows)) resize(id, size.cols, size.rows);
    } catch (error) {
      if (!wanted()) return;
      sessions.delete(id);
      patch(id, { state: "refused", failure: error instanceof OperationCancelledError ? null : error });
    }
  }

  /** Отправляет набранное программе. После конца терминала набирать некуда. */
  function input(id: string, data: string): void {
    const sessionId = sessions.get(id);
    if (!sessionId || viewOf(id)?.state !== "open") return;
    const sent = (inputs.get(sessionId) ?? Promise.resolve())
      .then(() => sendInput(sessionId, data))
      .then(
        () => { if (viewOf(id)?.inputLost) patch(id, { inputLost: false }); },
        (error: unknown) => { if (isTerminalFailure(error) && error.reason === "inputFull") patch(id, { inputLost: true }); },
      );
    inputs.set(sessionId, sent);
    void sent.then(() => { if (inputs.get(sessionId) === sent) inputs.delete(sessionId); });
  }

  /** Сообщает программе новый размер экрана. Терминал, который ещё открывается, узнает его, когда откроется. */
  function resize(id: string, cols: number, rows: number): void {
    sizes.set(id, { cols, rows });
    const sessionId = sessions.get(id);
    if (sessionId && viewOf(id)?.state === "open") void resizeTerminal(sessionId, { cols, rows }).catch(() => undefined);
  }

  /** Закрывает терминал вместе с вкладкой. */
  function close(id: string): void {
    const sessionId = sessions.get(id);
    sessions.delete(id);
    sizes.delete(id);
    cancelRead(slotOf(id));
    if (sessionId) closeTerminal(sessionId);
    const next = new Map(views.value);
    next.delete(id);
    views.value = next;
  }

  /** Что оборвёт закрытие этого терминала; `null` — ничего. */
  async function busyIn(view: TerminalView): Promise<BusyTerminal | null> {
    const sessionId = sessions.get(view.id);
    if (view.state !== "open" || !sessionId) return null;
    const { id, serverId } = view;
    // Что внутри контейнера или команды, отсюда не видно: она работает, пока не закончилась.
    if (view.command !== null) return { id, serverId, program: view.title };
    const job = await readTerminalJob(sessionId).catch(() => ({ state: "unknown" }) as const);
    // Пока шёл ответ, терминал мог закончиться сам.
    if (job.state === "idle" || viewOf(id)?.state !== "open") return null;
    return { id, serverId, program: job.state === "running" ? job.name : null };
  }

  /** Терминалы из этих, закрытие которых что-то оборвёт. Отвечает не позже чем через две секунды. */
  async function busy(wanted: (view: TerminalView) => boolean): Promise<BusyTerminal[]> {
    const found = await Promise.all([...views.value.values()].filter(wanted).map(busyIn));
    return found.filter((terminal) => terminal !== null);
  }

  /** Начинает слушать терминалы. Вызывается один раз при запуске. */
  async function watch(): Promise<void> {
    await onTerminalOutput(({ sessionId, data, size }) => {
      const id = ownerOf(sessionId);
      const sink = id === null ? undefined : sinks.get(id);
      const shown = (): void => { confirmOutput(sessionId, size); };
      if (sink) sink(data, shown);
      else shown();
    });
    await onTerminalClosed(({ sessionId, end }) => {
      const id = ownerOf(sessionId);
      if (id === null) return;
      sessions.delete(id);
      patch(id, { state: "ended", end });
    });
  }

  return { views, viewOf, add, attach, start, input, resize, close, busy, watch };
});
