/**
 * Состояние экрана Compose по серверам: запущенные проекты, найденные файлы,
 * открытый проект и сведения из его файлов. Всё принадлежит одному серверу и
 * одному сеансу: после отключения запись сервера стирается, а опоздавший ответ
 * отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { ComposeList, ComposeProfile, ComposeProject, ComposeSearch } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { mergeProjects, type ProjectRow } from "./projects";

/** Открытый проект: ключ строки и то, что нужно, чтобы узнать его под другим ключом. */
export interface OpenProject {
  key: string;
  name: string;
  directory: string | null;
  /** Его основной файл; `null` — неизвестен. */
  file: string | null;
  running: boolean;
}

/** Всё о проектах одного сервера. Объект каждый раз новый. */
export interface ComposeState {
  /** Запущенные проекты; `null` до первого удачного чтения. */
  list: ComposeList | null;
  /** Когда список прочитан, `Date.now()`. */
  readAt: number | null;
  /** Ошибка последнего чтения списка как есть; `null`, если оно удалось. */
  error: unknown;
  /** Сколько чтений списка идёт. */
  reading: number;
  /** Найденные файлы; `null`, пока поиск не кончился. */
  search: ComposeSearch | null;
  /** Сколько поисков файлов идёт. */
  searching: number;
  searchError: unknown;
  query: string;
  open: OpenProject | null;
  /** Сведения из файлов открытого проекта; `null`, пока не прочитаны. */
  profile: ComposeProfile | null;
  profileError: unknown;
  /** Выбранная служба открытого проекта. */
  service: string | null;
  notice: Notice | null;
  /** Проекты, действие с которыми ещё не кончилось: ключ строки и папка. */
  acting: ReadonlyMap<string, string | null>;
}

const empty: ComposeState = {
  list: null, readAt: null, error: null, reading: 0, search: null, searching: 0, searchError: null, query: "",
  open: null, profile: null, profileError: null, service: null, notice: null, acting: new Map(),
};

/** Ячейки чтений сервера: список, поиск файлов и сведения не вытесняют друг друга. */
const listSlotOf = (serverId: string): string => `compose:${serverId}`;
const searchSlotOf = (serverId: string): string => `compose-files:${serverId}`;
const profileSlotOf = (serverId: string): string => `compose-profile:${serverId}`;

export const useCompose = defineStore("compose", () => {
  const states = shallowRef<ReadonlyMap<string, ComposeState>>(new Map());
  /** Серверы, экран которых на странице. */
  const watched = new Set<string>();

  /** Состояние сервера. */
  function stateOf(serverId: string): ComposeState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<ComposeState>): void {
    states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
  }

  /** Все проекты сервера одним списком. */
  function rowsOf(serverId: string): ProjectRow[] {
    const { list, search } = stateOf(serverId);
    return mergeProjects(list, search);
  }

  /** Строка открытого проекта; `null`, если открыт список. */
  function openRow(serverId: string): ProjectRow | null {
    const { open } = stateOf(serverId);
    return open && (rowsOf(serverId).find((row) => row.key === open.key) ?? null);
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
   * Читает запущенные проекты. `background` — экран обновляет показанное сам.
   * Ошибку не бросает: она записывается рядом с прежним списком, который
   * остаётся на месте. Если без пользователя к серверу уже не подключиться,
   * сеанс закрывается: иначе экран сам повторял бы вопрос каждый период.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    patch(serverId, { reading: stateOf(serverId).reading + 1 });
    try {
      const list = await runOperation<ComposeList>("list_compose_projects", { serverId }, { slot: listSlotOf(serverId), background });
      if (!current()) return;
      patch(serverId, { list, readAt: Date.now(), error: null, reading: stateOf(serverId).reading - 1 });
      follow(serverId);
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error)) return;
      const reading = stateOf(serverId).reading - 1;
      patch(serverId, error instanceof OperationCancelledError ? { reading } : { error, reading });
    }
  }

  /** Ищет файлы на диске. Поиск идёт долго, поэтому по расписанию не повторяется. */
  async function find(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    patch(serverId, { searching: stateOf(serverId).searching + 1, searchError: null });
    try {
      const search = await runOperation<ComposeSearch>("find_compose_files", { serverId }, { slot: searchSlotOf(serverId), background: true });
      if (!current()) return;
      patch(serverId, { search, searching: stateOf(serverId).searching - 1 });
      follow(serverId);
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error)) return;
      const searching = stateOf(serverId).searching - 1;
      patch(serverId, error instanceof OperationCancelledError ? { searching } : { searching, searchError: error });
    }
  }

  /** Бросает поиск файлов: он занимает соединение, которое нужно действию. */
  function stopSearch(serverId: string): void {
    cancelRead(searchSlotOf(serverId));
  }

  /** Читает файлы открытого проекта. Прежние сведения остаются, пока нет новых. */
  async function readProfile(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    const row = openRow(serverId);
    if (!current || !row) return;
    try {
      const profile = await runOperation<ComposeProfile>("read_compose_project", { serverId, target: row.target }, { slot: profileSlotOf(serverId), background: true });
      if (current()) setProfile(serverId, row.key, profile, null);
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error) || error instanceof OperationCancelledError) return;
      setProfile(serverId, row.key, null, error);
    }
  }

  /** Записывает сведения из файлов, если открыт тот же проект: ответ о прежнем к нему не относится. */
  function setProfile(serverId: string, key: string, profile: ComposeProfile | null, error: unknown): void {
    if (isConnected(serverId) && stateOf(serverId).open?.key === key) patch(serverId, { profile, profileError: error });
  }

  /**
   * Находит открытый проект среди новых строк. Запущенный из папки меняет
   * ключ, а удалённый снова становится папкой: страница остаётся с ним. Если
   * проекта больше нет, показан список, и об этом сказано.
   */
  function follow(serverId: string): void {
    const { open, acting, notice } = stateOf(serverId);
    if (!open) return;
    const rows = rowsOf(serverId);
    if (rows.some((row) => row.key === open.key)) return;
    // В одной папке бывают разные проекты: продолжением считается только запущенный из того же файла или сам этот файл.
    const next = open.directory === null ? undefined : rows.find((row) => row.directory === open.directory
      && (row.running !== null) !== open.running
      && (open.file === null || !row.files.length || row.files.includes(open.file)));
    const expected = acting.has(open.key);
    show(serverId, next ?? null);
    if (!next && !expected && !notice) setNotice(serverId, { text: [i18n.global.t("compose.outcome.vanished", { name: open.name })], failed: false });
  }

  /** Открывает страницу проекта; `null` возвращает к списку. */
  function show(serverId: string, row: ProjectRow | null): void {
    cancelRead(profileSlotOf(serverId));
    patch(serverId, { open: row && { key: row.key, name: row.name, directory: row.directory, file: row.files[0] ?? null, running: row.running !== null }, profile: null, profileError: null, service: null });
    if (row) void readProfile(serverId);
  }

  /** Выбирает службу открытого проекта; `null` снимает выбор. */
  function selectService(serverId: string, service: string | null): void {
    patch(serverId, { service });
  }

  /** Принимает новое состояние проекта: строка обновляется сразу, новая добавляется. */
  function adopt(serverId: string, project: ComposeProject): void {
    const { list } = stateOf(serverId);
    if (!isConnected(serverId) || !list) return;
    const known = list.projects.some((item) => item.name === project.name);
    patch(serverId, { list: { ...list, projects: known ? list.projects.map((item) => (item.name === project.name ? project : item)) : [...list.projects, project] } });
    follow(serverId);
  }

  /** Убирает запущенный проект, контейнеров которого больше нет. */
  function drop(serverId: string, name: string): void {
    const { list } = stateOf(serverId);
    if (!isConnected(serverId) || !list) return;
    patch(serverId, { list: { ...list, projects: list.projects.filter((item) => item.name !== name) } });
    follow(serverId);
  }

  /** Меняет поиск; список уже на месте, сервер не спрашивается. */
  function search(serverId: string, query: string): void {
    patch(serverId, { query });
  }

  /** Показывает или убирает сообщение об итоге действия. */
  function setNotice(serverId: string, notice: Notice | null): void {
    if (isConnected(serverId)) patch(serverId, { notice });
  }

  /**
   * Отмечает, что действие с проектом началось или кончилось. В конце бросается
   * чтение файлов, начатое до итога: оно вернуло бы прежние изменения.
   */
  function setActing(serverId: string, row: ProjectRow, acting: boolean): void {
    if (!isConnected(serverId)) return;
    if (!acting) cancelRead(profileSlotOf(serverId));
    const next = new Map(stateOf(serverId).acting);
    if (acting) next.set(row.key, row.directory);
    else next.delete(row.key);
    patch(serverId, { acting: next });
  }

  /** Идёт ли действие с этим проектом. Запущенный из папки меняет ключ раньше, чем действие кончится, и узнаётся по папке. */
  function isActing(serverId: string, row: ProjectRow): boolean {
    const { acting } = stateOf(serverId);
    return acting.has(row.key) || (row.directory !== null && [...acting.values()].includes(row.directory));
  }

  /** Экран сервера на странице. Файлы ищутся, если их ещё не искали. */
  function enter(serverId: string): void {
    watched.add(serverId);
    if (!stateOf(serverId).search) void find(serverId);
    if (stateOf(serverId).open) void readProfile(serverId);
  }

  /** Экран ушёл со страницы: идущие чтения бросаются, чтобы не задержать следующий. */
  function leave(serverId: string): void {
    watched.delete(serverId);
    cancelRead(listSlotOf(serverId));
    cancelRead(profileSlotOf(serverId));
    stopSearch(serverId);
  }

  /** Смотрят ли сейчас на экран этого сервера: задавать вопрос можно только тогда. */
  function isWatched(serverId: string): boolean {
    return watched.has(serverId);
  }

  /** Перечитывает показанное после действия, если на него смотрят, и продолжает брошенный поиск файлов. */
  async function refresh(serverId: string, background = true): Promise<void> {
    if (!watched.has(serverId)) return;
    await read(serverId, background);
    if (!watched.has(serverId)) return;
    if (!stateOf(serverId).search) void find(serverId);
    await readProfile(serverId);
  }

  // Сеанс закрыт: всё о проектах сервера стирается, следующий сеанс начинает с пустого места.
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

  return { stateOf, rowsOf, openRow, read, find, stopSearch, readProfile, setProfile, show, selectService, adopt, drop, search, setNotice, setActing, isActing, enter, leave, isWatched, refresh };
});
