/**
 * Состояние экрана «Порты и соединения» по серверам. Порты читаются без root и
 * по расписанию, программы чужих пользователей — от root и только когда
 * появился порт, о котором ещё не спрашивали: каждый sudo остаётся в журнале
 * сервера. Всё принадлежит одному серверу и одному сеансу.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { SocketList, SocketOwners, SocketProgram } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { needsOwners, pageSize, type SocketTab } from "./sockets";

/** Экран одного сервера. Объект каждый раз новый. */
export interface SocketsState {
  /** Порты и соединения; `null` до первого удачного чтения. */
  list: SocketList | null;
  readAt: number | null;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  reading: boolean;
  /** Программы по номеру сокета, прочитанные от root. */
  programs: ReadonlyMap<string, readonly SocketProgram[]>;
  /** О каких сокетах root уже спросили. */
  asked: ReadonlySet<string>;
  /** Когда программы прочитаны; `null`, если ещё нет. */
  programsAt: number | null;
  /** Почему root недоступен; `null`, если доступен или ещё не спрашивали. */
  denied: Extract<SocketOwners, { status: "unknown" }> | null;
  /** Ошибка чтения программ как есть. */
  programsError: unknown;
  readingPrograms: boolean;
  tab: SocketTab;
  queries: Readonly<Record<SocketTab, string>>;
  /** Показывать только порты, доступные не одному серверу. */
  wideOnly: boolean;
  /** Сколько строк списка портов показано. */
  shown: number;
  /** Ключ выбранной строки. */
  selected: string | null;
}

const empty: SocketsState = {
  list: null, readAt: null, error: null, reading: false,
  programs: new Map(), asked: new Set(), programsAt: null, denied: null, programsError: null, readingPrograms: false,
  tab: "ports", queries: { ports: "", outgoing: "" }, wideOnly: false, shown: pageSize, selected: null,
};

/** Ячейки чтений сервера: программы не вытесняют список и наоборот. */
const slotOf = (serverId: string): string => `sockets:${serverId}`;
const programsSlotOf = (serverId: string): string => `socket-owners:${serverId}`;

export const useSockets = defineStore("sockets", () => {
  const states = shallowRef<ReadonlyMap<string, SocketsState>>(new Map());
  /** Серверы, экран которых сейчас на странице. */
  const watched = new Set<string>();
  /** Серверы, которые сейчас перечитываются по просьбе пользователя. */
  const refreshing = new Set<string>();
  /** Сколько чтений ячейки идёт: вытесненное чтение ещё не значит, что читать перестали. */
  const inFlight = new Map<string, number>();

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): SocketsState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<SocketsState>): void {
    states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
  }

  /** Меняет счёт идущих чтений ячейки и возвращает, идёт ли ещё хоть одно. */
  function count(slot: string, change: 1 | -1): boolean {
    const left = Math.max(0, (inFlight.get(slot) ?? 0) + change);
    inFlight.set(slot, left);
    return left > 0;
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
   * Читает порты и отвечает, пришёл ли свежий список. `background` — экран
   * обновляет показанное сам. Ошибку не бросает: она записывается рядом с прежним ответом. Если без пользователя к
   * серверу уже не подключиться, сеанс закрывается: иначе экран сам повторял бы
   * вопрос каждый период.
   */
  async function read(serverId: string, background: boolean): Promise<boolean> {
    const current = sessionCheck(serverId);
    if (!current) return false;
    const slot = slotOf(serverId);
    patch(serverId, { reading: count(slot, 1) });
    try {
      const list = await runOperation<SocketList>("read_sockets", { serverId }, { slot, background });
      const reading = count(slot, -1);
      if (!current()) return false;
      patch(serverId, { list, readAt: Date.now(), error: null, reading });
      return true;
    } catch (error) {
      const reading = count(slot, -1);
      if (!current() || endSessionAfter(serverId, error)) return false;
      patch(serverId, error instanceof OperationCancelledError ? { reading } : { error, reading });
      return false;
    }
  }

  /** Читает программы от root. Ошибку не бросает; прочитанное раньше остаётся. */
  async function readPrograms(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    const { list } = stateOf(serverId);
    if (!current || !list || list.allPrograms) return;
    // Порт, открытый уже после этого списка, спросят в следующий раз.
    const asked = new Set(list.listeners.map(({ socket }) => socket));
    const slot = programsSlotOf(serverId);
    patch(serverId, { readingPrograms: count(slot, 1) });
    try {
      const owners = await runOperation<SocketOwners>("read_socket_owners", { serverId }, { slot, background: true });
      const readingPrograms = count(slot, -1);
      if (!current()) return;
      if (owners.status === "unknown") {
        patch(serverId, { denied: owners, programs: new Map(), asked: new Set(), programsError: null, readingPrograms });
        return;
      }
      const programs = new Map<string, SocketProgram[]>();
      for (const program of owners.programs) programs.set(program.socket, [...(programs.get(program.socket) ?? []), program]);
      patch(serverId, { programs, asked, programsAt: Date.now(), denied: null, programsError: null, readingPrograms });
    } catch (error) {
      const readingPrograms = count(slot, -1);
      if (!current() || endSessionAfter(serverId, error)) return;
      patch(serverId, error instanceof OperationCancelledError ? { readingPrograms } : { programsError: error, denied: null, readingPrograms });
    }
  }

  /**
   * Обновление по расписанию. Root спрашивается только о новых портах, а после
   * отказа или сбоя — лишь по просьбе пользователя. Чтение, которого он ждёт,
   * расписание не вытесняет.
   */
  async function poll(serverId: string): Promise<void> {
    if (refreshing.has(serverId) || !await read(serverId, true)) return;
    const { list, asked, denied, programsError, readingPrograms } = stateOf(serverId);
    if (!watched.has(serverId) || !list || denied || programsError || readingPrograms) return;
    if (needsOwners(list, asked)) await readPrograms(serverId);
  }

  /**
   * Перечитывает всё сейчас, по просьбе пользователя. Чтение по расписанию, если
   * оно идёт, бросается: программы нужно спросить по свежему списку.
   */
  async function refresh(serverId: string): Promise<void> {
    if (refreshing.has(serverId)) return;
    refreshing.add(serverId);
    try {
      if (await read(serverId, false) && watched.has(serverId)) await readPrograms(serverId);
    } finally {
      refreshing.delete(serverId);
    }
  }

  /** Меняет то, что решает пользователь экрана. Сервер не спрашивается. */
  function show(serverId: string, change: Partial<Pick<SocketsState, "tab" | "wideOnly">>): void {
    patch(serverId, { ...change, shown: pageSize });
  }

  /** Меняет поиск показанного списка. */
  function search(serverId: string, query: string): void {
    const { tab, queries } = stateOf(serverId);
    patch(serverId, { queries: { ...queries, [tab]: query }, shown: pageSize });
  }

  /** Показывает следующую часть строк. */
  function more(serverId: string): void {
    patch(serverId, { shown: stateOf(serverId).shown + pageSize });
  }

  /** Выбирает строку по ключу; `null` снимает выбор. */
  function select(serverId: string, key: string | null): void {
    patch(serverId, { selected: key });
  }

  /** Экран сервера на странице. */
  function enter(serverId: string): void {
    watched.add(serverId);
  }

  /** Экран сервера ушёл со страницы: идущие чтения бросаются, чтобы не задержать следующий раздел. */
  function leave(serverId: string): void {
    watched.delete(serverId);
    cancelRead(slotOf(serverId));
    cancelRead(programsSlotOf(serverId));
  }

  // Сеанс закрыт: всё о портах сервера стирается, следующий сеанс начинает с пустого места.
  watch(
    () => [...states.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(states.value);
      for (const serverId of closed) {
        next.delete(serverId);
        inFlight.delete(slotOf(serverId));
        inFlight.delete(programsSlotOf(serverId));
      }
      states.value = next;
    },
    { flush: "sync" },
  );

  return { stateOf, poll, refresh, readPrograms, show, search, more, select, enter, leave };
});
