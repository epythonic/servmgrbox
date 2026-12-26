/**
 * Состояние экрана «Файлы» по серверам: открытая папка, порядок, показ
 * скрытых, поиск, прочитанные записи и выбор. Всё принадлежит одному серверу
 * и одному сеансу: после отключения запись сервера стирается, а ответ,
 * опоздавший к закрытому сеансу или к уже другой папке, отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { FolderEntry, FolderPage, FolderRequest, FolderSort } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { OperationCancelledError } from "@/shared/lib/operation-queue";

/** Сколько записей читается за раз. */
export const pageSize = 200;

/** Сообщение экрана о том, чем кончилось действие. */
export interface FolderNotice {
  /** Абзацы сообщения, уже на языке интерфейса. */
  text: readonly string[];
  failed: boolean;
}

/** Папка одного сервера. Объект каждый раз новый. */
export interface FolderState {
  path: string;
  sort: FolderSort;
  descending: boolean;
  showHidden: boolean;
  /** Часть имени, по которой ищут во всей папке. */
  filter: string;
  /** Записи, прочитанные для нынешних пути, порядка и поиска. */
  entries: readonly FolderEntry[];
  total: number;
  hiddenCount: number;
  hasMore: boolean;
  truncated: boolean;
  /** Сколько записей пропущено из-за имён. */
  unnamed: number;
  /** Есть ли удачное чтение для нынешних пути, порядка и поиска. */
  loaded: boolean;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  reading: boolean;
  /** Пути выбранных записей. */
  selected: ReadonlySet<string>;
  /** Итог последнего действия; `null`, если показывать нечего. */
  notice: FolderNotice | null;
}

const empty: FolderState = {
  path: "/", sort: "name", descending: false, showHidden: false, filter: "",
  entries: [], total: 0, hiddenCount: 0, hasMore: false, truncated: false, unnamed: 0,
  loaded: false, error: null, reading: false, selected: new Set(), notice: null,
};

/** Ячейка чтения папки: у каждого сервера своя. */
const slotOf = (serverId: string): string => `files:${serverId}`;

/** То, от чего зависит содержимое списка: ответ на другой запрос к нему не относится. */
function viewOf(state: FolderState): string {
  return JSON.stringify([state.path, state.sort, state.descending, state.showHidden, state.filter]);
}

export const useFiles = defineStore("files", () => {
  const states = shallowRef<ReadonlyMap<string, FolderState>>(new Map());
  /** Сколько чтений сервера сейчас идёт: вытесненное чтение ещё не значит, что читать перестали. */
  const inFlight = new Map<string, number>();

  /** Папка сервера; до первого чтения — корень с настройками по умолчанию. */
  function stateOf(serverId: string): FolderState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<FolderState>): void {
    const next = new Map(states.value);
    next.set(serverId, { ...stateOf(serverId), ...change });
    states.value = next;
  }

  /** Меняет счёт идущих чтений сервера и возвращает, идёт ли ещё хоть одно. */
  function count(serverId: string, change: 1 | -1): boolean {
    const left = (inFlight.get(serverId) ?? 0) + change;
    if (left > 0) inFlight.set(serverId, left);
    else inFlight.delete(serverId);
    return left > 0;
  }

  /**
   * Читает папку сервера. `append` дочитывает следующую страницу; без него
   * список читается заново, и столько записей, сколько уже показано, чтобы
   * после действия список не укоротился. Ничего не делает, если сеанс не
   * открыт. Ошибку не бросает: она записывается в состояние вместо списка.
   * Если без пользователя к серверу уже не подключиться, сеанс закрывается.
   */
  async function read(serverId: string, append = false): Promise<void> {
    const session = sessionOf(serverId);
    if (session?.state !== "connected") return;
    const openedAt = session.connectedAt;
    const before = stateOf(serverId);
    const view = viewOf(before);
    /** Тот же ли сеанс открыт и та же ли папка показана: иначе ответ уже не нужен. */
    const current = (): boolean => {
      const now = sessionOf(serverId);
      return now?.state === "connected" && now.connectedAt === openedAt && viewOf(stateOf(serverId)) === view;
    };
    const shown = before.loaded ? before.entries.length : 0;
    const request: FolderRequest = {
      path: before.path, showHidden: before.showHidden, sort: before.sort, descending: before.descending, filter: before.filter,
      offset: append ? shown : 0,
      limit: append ? pageSize : Math.max(pageSize, shown),
    };
    patch(serverId, { reading: count(serverId, 1) });
    try {
      const page = await runOperation<FolderPage>("list_remote_folder", { serverId, request }, { slot: slotOf(serverId), subject: before.path });
      const reading = count(serverId, -1);
      if (!current()) {
        if (isConnected(serverId)) patch(serverId, { reading });
        return;
      }
      const now = stateOf(serverId);
      // Запись могла появиться между страницами и сдвинуть остальные: повторы отбрасываются.
      const known = new Set(append ? now.entries.map((entry) => entry.path) : []);
      const entries = append ? [...now.entries, ...page.items.filter((entry) => !known.has(entry.path))] : page.items;
      const present = new Set(entries.map((entry) => entry.path));
      patch(serverId, {
        entries, total: page.total, hiddenCount: page.hiddenCount, hasMore: page.hasMore, truncated: page.truncated, unnamed: page.unnamed,
        loaded: true, error: null, reading,
        selected: new Set([...now.selected].filter((path) => present.has(path))),
      });
    } catch (error) {
      const reading = count(serverId, -1);
      if (endSessionAfter(serverId, error)) return;
      if (!current()) {
        if (isConnected(serverId)) patch(serverId, { reading });
        return;
      }
      // Чтение вытеснено более новым или отменено в списке операций: сбоем это не считается.
      if (error instanceof OperationCancelledError) patch(serverId, { reading });
      else patch(serverId, { entries: [], total: 0, hasMore: false, loaded: false, error, reading, selected: new Set() });
    }
  }

  /** Меняет то, от чего зависит список, и читает его заново с начала. */
  function show(serverId: string, change: Partial<Pick<FolderState, "path" | "sort" | "descending" | "showHidden" | "filter">>): Promise<void> {
    patch(serverId, { ...change, entries: [], total: 0, hasMore: false, truncated: false, loaded: false, error: null, selected: new Set() });
    return read(serverId);
  }

  /** Открывает папку: поиск и выбор прежней папки к ней не относятся. */
  function open(serverId: string, path: string): Promise<void> {
    return show(serverId, { path, filter: "" });
  }

  /**
   * Запоминает папку, которую нужно показать, не читая её: экран прочитает
   * сам, когда появится. Так папку открывают из другого раздела. `entry` — имя
   * записи, ради которой её открывают: если она скрытая, показываются и скрытые.
   */
  function prepare(serverId: string, path: string, entry = ""): void {
    patch(serverId, { path, showHidden: stateOf(serverId).showHidden || entry.startsWith("."), filter: "", entries: [], total: 0, hasMore: false, truncated: false, loaded: false, error: null, selected: new Set() });
  }

  /** Упорядочивает по столбцу; повторный выбор столбца меняет направление. */
  function sortBy(serverId: string, sort: FolderSort): Promise<void> {
    const state = stateOf(serverId);
    return show(serverId, { sort, descending: state.sort === sort ? !state.descending : false });
  }

  /** Показывает или прячет скрытые записи. */
  function setHidden(serverId: string, showHidden: boolean): Promise<void> {
    return show(serverId, { showHidden });
  }

  /** Ищет по части имени во всей папке; пустая строка показывает всё. */
  function search(serverId: string, filter: string): Promise<void> {
    if (filter === stateOf(serverId).filter) return Promise.resolve();
    return show(serverId, { filter });
  }

  /** Дочитывает следующую страницу. */
  function more(serverId: string): Promise<void> {
    return read(serverId, true);
  }

  /** Выбирает запись или снимает с неё выбор. */
  function toggle(serverId: string, path: string): void {
    const selected = new Set(stateOf(serverId).selected);
    if (!selected.delete(path)) selected.add(path);
    patch(serverId, { selected });
  }

  /** Выбирает все показанные записи или снимает выбор со всех. */
  function selectAll(serverId: string, on: boolean): void {
    patch(serverId, { selected: new Set(on ? stateOf(serverId).entries.map((entry) => entry.path) : []) });
  }

  /** Показывает итог действия или убирает его. */
  function setNotice(serverId: string, notice: FolderNotice | null): void {
    if (isConnected(serverId)) patch(serverId, { notice });
  }

  /** Серверы, чей экран «Файлы» сейчас на странице. */
  const watched = new Set<string>();

  /** Экран сервера появился на странице: его папка читается. */
  function enter(serverId: string): Promise<void> {
    watched.add(serverId);
    return read(serverId);
  }

  /** Экран сервера ушёл со страницы: идущее чтение бросается. */
  function leave(serverId: string): void {
    watched.delete(serverId);
    stop(serverId);
  }

  /** Показана ли сейчас на странице эта папка этого сервера. */
  function shows(serverId: string, path: string): boolean {
    return watched.has(serverId) && isConnected(serverId) && stateOf(serverId).path === path;
  }

  /**
   * Перечитывает папку после действия, если на неё смотрят. Действие ждёт
   * своей очереди и ответа сервера, и за это время экран могли закрыть: тогда
   * папку прочитает следующий показ экрана.
   */
  function refresh(serverId: string): Promise<void> {
    return watched.has(serverId) ? read(serverId) : Promise.resolve();
  }

  /**
   * Бросает идущее чтение сервера: на папку больше не смотрят. Соединение у
   * экранов сервера одно, и зависшее чтение задержало бы следующий раздел.
   */
  function stop(serverId: string): void {
    cancelRead(slotOf(serverId));
  }

  // Сеанс закрыт: папка, выбор и итоги сервера стираются, следующий сеанс начинает с корня.
  watch(
    () => [...states.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(states.value);
      for (const serverId of closed) {
        next.delete(serverId);
        inFlight.delete(serverId);
        watched.delete(serverId);
      }
      states.value = next;
    },
    { flush: "sync" },
  );

  return { stateOf, read, enter, leave, refresh, shows, open, prepare, sortBy, setHidden, search, more, toggle, selectAll, setNotice, stop };
});
