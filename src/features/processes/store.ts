/**
 * Состояние экрана «Процессы» по серверам: список с нагрузкой, поиск, порядок,
 * выбранный процесс и сведения о нём. Всё принадлежит одному серверу и одному
 * сеансу.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { ProcessDetails, ProcessList } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { isProcessFailure } from "@/shared/lib/process-failure";
import { freshAfterMs, pageSize, rowsOf, staleAfterMs, type ProcessRow, type Sorting } from "./processes";

/** Выбранный процесс: он остаётся на экране и после своего конца. */
export interface Selection {
  /** Процесс, каким его видели последний раз. */
  row: ProcessRow;
  /** Процесса больше нет. */
  ended: boolean;
  /** Сведения, которых нет в списке; `null`, пока не прочитаны. */
  details: ProcessDetails | null;
  /** Ошибка чтения сведений как есть. */
  error: unknown;
}

/** Экран одного сервера. Объект каждый раз новый. */
export interface ProcessesState {
  /** Список последнего удачного чтения; `null` до первого. */
  list: ProcessList | null;
  /** Его строки с нагрузкой. */
  rows: readonly ProcessRow[];
  readAt: number | null;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  query: string;
  sorting: Sorting;
  /** Показывать потоки ядра. */
  kernel: boolean;
  shown: number;
  selection: Selection | null;
  /** Процессы, которым сейчас отправляется сигнал. */
  acting: ReadonlySet<string>;
  notice: Notice | null;
}

const empty: ProcessesState = {
  list: null, rows: [], readAt: null, error: null,
  query: "", sorting: "cpu", kernel: false, shown: pageSize, selection: null, acting: new Set(), notice: null,
};

/** Ячейки чтений сервера: сведения не вытесняют список и наоборот. */
const slotOf = (serverId: string): string => `processes:${serverId}`;
const detailsSlotOf = (serverId: string): string => `process:${serverId}`;

export const useProcesses = defineStore("processes", () => {
  const states = shallowRef<ReadonlyMap<string, ProcessesState>>(new Map());
  /** Сведения каких процессов читаются сейчас: сервер и ключ. */
  const fetching = new Map<string, string>();

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): ProcessesState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. После закрытия сеанса писать некуда. */
  function patch(serverId: string, change: Partial<ProcessesState>): void {
    if (isConnected(serverId)) states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
  }

  /** Проверка «тот же ли сеанс открыт»; `null`, если сеанса нет. */
  function sessionCheck(serverId: string): (() => boolean) | null {
    const session = sessionOf(serverId);
    if (session?.state !== "connected") return null;
    const openedAt = session.connectedAt;
    return () => {
      const now = sessionOf(serverId);
      return now?.state === "connected" && now.connectedAt === openedAt;
    };
  }

  /**
   * Читает список. `background` — экран обновляет показанное сам. Ошибку не
   * бросает: она записывается рядом с прежним ответом. Если без пользователя к
   * серверу уже не подключиться, сеанс закрывается.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    const { list: previous, readAt } = stateOf(serverId);
    const passed = readAt === null ? Infinity : Date.now() - readAt;
    const comparable = passed >= freshAfterMs && passed < staleAfterMs;
    try {
      const list = await runOperation<ProcessList>("list_processes", { serverId, twice: !comparable }, { slot: slotOf(serverId), background });
      if (!current()) return;
      const rows = rowsOf(list, previous);
      const { selection } = stateOf(serverId);
      const now = selection && rows.find(({ key }) => key === selection.row.key);
      patch(serverId, { list, rows, readAt: Date.now(), error: null, selection: selection && (now ? { ...selection, row: now } : { ...selection, ended: true }) });
      // Чтение сведений могли прервать, уйдя с экрана.
      const chosen = stateOf(serverId).selection;
      if (chosen && !chosen.ended && !chosen.details && chosen.error === null && fetching.get(serverId) !== chosen.row.key) void readDetails(serverId, chosen.row);
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error) || error instanceof OperationCancelledError) return;
      patch(serverId, { error });
    }
  }

  /** Выбирает процесс и читает сведения о нём; `null` снимает выбор. */
  async function select(serverId: string, key: string | null): Promise<void> {
    cancelRead(detailsSlotOf(serverId));
    const row = stateOf(serverId).rows.find((one) => one.key === key);
    if (!row) {
      patch(serverId, { selection: null });
      return;
    }
    patch(serverId, { selection: { row, ended: false, details: null, error: null } });
    await readDetails(serverId, row);
  }

  /** Читает сведения о выбранном процессе. Ошибку не бросает: она остаётся при выборе. */
  async function readDetails(serverId: string, row: ProcessRow): Promise<void> {
    const { key } = row;
    const current = sessionCheck(serverId);
    if (!current) return;
    /** Дописывает к выбранному, если выбран всё ещё он. */
    const add = (change: Partial<Selection>): void => {
      const { selection } = stateOf(serverId);
      if (current() && selection?.row.key === key) patch(serverId, { selection: { ...selection, ...change } });
    };
    fetching.set(serverId, key);
    try {
      add({ details: await runOperation<ProcessDetails>("read_process", { serverId, pid: row.pid, startedTicks: row.startedTicks }, { slot: detailsSlotOf(serverId), background: true }) });
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error) || error instanceof OperationCancelledError) return;
      add(isProcessFailure(error) && error.reason === "gone" ? { ended: true } : { error });
    } finally {
      if (fetching.get(serverId) === key) fetching.delete(serverId);
    }
  }

  /** Меняет то, что решает пользователь экрана. Сервер не спрашивается. */
  function show(serverId: string, change: Partial<Pick<ProcessesState, "query" | "sorting" | "kernel">>): void {
    patch(serverId, { ...change, shown: pageSize });
  }

  /** Показывает следующую часть строк. */
  function more(serverId: string): void {
    patch(serverId, { shown: stateOf(serverId).shown + pageSize });
  }

  /** Отмечает, что процессу отправляется сигнал, или снимает отметку. */
  function setActing(serverId: string, key: string, acting: boolean): void {
    const next = new Set(stateOf(serverId).acting);
    if (acting) next.add(key);
    else next.delete(key);
    patch(serverId, { acting: next });
  }

  /** Показывает итог действия на экране сервера. */
  function setNotice(serverId: string, notice: Notice | null): void {
    patch(serverId, { notice });
  }

  /** Экран сервера ушёл со страницы: идущие чтения бросаются, чтобы не задержать следующий раздел. */
  function leave(serverId: string): void {
    cancelRead(slotOf(serverId));
    cancelRead(detailsSlotOf(serverId));
  }

  // Сеанс закрыт: всё о процессах сервера стирается, следующий сеанс начинает с пустого места.
  watch(
    () => [...states.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(states.value);
      for (const serverId of closed) next.delete(serverId);
      states.value = next;
    },
    { flush: "sync" },
  );

  return { stateOf, read, select, show, more, setActing, setNotice, leave };
});
