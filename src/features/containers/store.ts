/**
 * Состояние экранов контейнеров по серверам: четыре списка, поиск, выбор,
 * нагрузка и сведения о выбранном контейнере. Всё принадлежит одному серверу и
 * одному сеансу: после отключения запись сервера стирается, а опоздавший ответ
 * отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { Container, ContainerLoad, ContainerProfile, ResourceList } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import { isContainerFailure } from "@/shared/lib/container-failure";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { keyOf, loadPeriodMs, pageSize, type ContainerFilter, type ItemOf, type ResourceSection } from "./containers";
import type { Creation } from "./creation";

/** Сообщение на экране: итог действия абзацами. */
export interface Notice {
  text: readonly string[];
  failed: boolean;
}

/** Один список сервера. Объект каждый раз новый. */
export interface ListState<T> {
  /** Все записи; `null` до первого удачного чтения. */
  items: readonly T[] | null;
  truncated: boolean;
  /** Когда список прочитан, `Date.now()`. */
  readAt: number | null;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  /** Сколько чтений списка идёт. */
  reading: number;
  query: string;
  /** Сколько строк таблицы показано. */
  shown: number;
  /** Ключ выбранной записи. */
  selected: string | null;
  notice: Notice | null;
}

/** Всё о контейнерах одного сервера. */
export interface ContainersState {
  lists: { readonly [S in ResourceSection]: ListState<ItemOf[S]> };
  filter: ContainerFilter;
  load: readonly ContainerLoad[];
  /** Когда нагрузка прочитана или когда её пробовали прочитать. */
  loadAt: number | null;
  /** Сведения о выбранном контейнере; `null`, пока не прочитаны. */
  profile: ContainerProfile | null;
  profileError: unknown;
  detailsOpen: boolean;
  /** Записи, действие с которыми ещё не кончилось: ключи всех списков. */
  acting: ReadonlySet<string>;
  /** Последнее создание контейнера; после удачи и после отказа пользователя его нет. */
  creation: Creation | null;
}

const emptyList = { items: null, truncated: false, readAt: null, error: null, reading: 0, query: "", shown: pageSize, selected: null, notice: null };
const empty: ContainersState = {
  lists: { containers: emptyList, images: emptyList, volumes: emptyList, networks: emptyList },
  filter: "all", load: [], loadAt: null, profile: null, profileError: null, detailsOpen: false, acting: new Set(), creation: null,
};

/** Команда, которая читает список. */
const listCommands = { containers: "list_containers", images: "list_images", volumes: "list_volumes", networks: "list_networks" } as const satisfies Record<ResourceSection, string>;

/** Ячейки чтений сервера: списки, нагрузка и сведения не вытесняют друг друга. */
const slotOf = (serverId: string, section: ResourceSection): string => `${section}:${serverId}`;
const loadSlotOf = (serverId: string): string => `containers-load:${serverId}`;
const profileSlotOf = (serverId: string): string => `containers-profile:${serverId}`;

export const useContainers = defineStore("containers", () => {
  const states = shallowRef<ReadonlyMap<string, ContainersState>>(new Map());
  /** Разделы на странице: `раздел:сервер`. */
  const watched = new Set<string>();

  /** Состояние сервера. */
  function stateOf(serverId: string): ContainersState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<ContainersState>): void {
    states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
  }

  /** Записывает часть состояния одного списка. */
  function patchList<S extends ResourceSection>(serverId: string, section: S, change: Partial<ListState<ItemOf[S]>>): void {
    const { lists } = stateOf(serverId);
    patch(serverId, { lists: { ...lists, [section]: { ...lists[section], ...change } } });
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
   * Читает список целиком. `background` — экран обновляет показанное сам.
   * Ошибку не бросает: она записывается рядом с прежним списком, который
   * остаётся на месте. Если без пользователя к серверу уже не подключиться,
   * сеанс закрывается: иначе экран сам повторял бы вопрос каждый период.
   */
  async function read<S extends ResourceSection>(serverId: string, section: S, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    /** Состояние списка сейчас. */
    const list = (): ListState<ItemOf[S]> => stateOf(serverId).lists[section];
    // Нагрузка держит то же соединение две секунды; просьба пользователя ждать её не должна.
    if (!background) cancelRead(loadSlotOf(serverId));
    patchList(serverId, section, { reading: list().reading + 1 });
    try {
      const answer = await runOperation<ResourceList<ItemOf[S]>>(listCommands[section], { serverId }, { slot: slotOf(serverId, section), background });
      if (!current()) return;
      const { selected } = list();
      // Имя исчезнувшего есть только в прежнем списке, поэтому выбор снимается до его замены.
      if (selected !== null && !answer.items.some((item) => keyOf[section](item) === selected)) lose(serverId, section, selected);
      patchList(serverId, section, { items: answer.items, truncated: answer.truncated, readAt: Date.now(), error: null, reading: list().reading - 1 });
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error)) return;
      patchList(serverId, section, error instanceof OperationCancelledError ? { reading: list().reading - 1 } : { error, reading: list().reading - 1 });
    }
  }

  /** Выбранной записи больше нет: выбор снимается, а о контейнере, который был открыт, сказано. */
  function lose(serverId: string, section: ResourceSection, key: string): void {
    const { acting, lists } = stateOf(serverId);
    const name = lists.containers.items?.find((item) => item.id === key)?.name ?? key.slice(0, 12);
    const expected = acting.has(key);
    select(serverId, section, null);
    if (section === "containers" && !expected) setNotice(serverId, section, { text: [i18n.global.t("containers.outcome.vanished", { name })], failed: false });
  }

  /** Читает нагрузку. Её отсутствие — не ошибка: в таблице останется «нет данных». */
  async function readLoad(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    try {
      const load = await runOperation<ContainerLoad[]>("read_container_load", { serverId }, { slot: loadSlotOf(serverId), background: true });
      if (current()) patch(serverId, { load, loadAt: Date.now() });
    } catch (error) {
      // Отменённое чтение повторится при следующем обновлении, неудачное — через свой период.
      if (current() && !endSessionAfter(serverId, error) && !(error instanceof OperationCancelledError)) patch(serverId, { load: [], loadAt: Date.now() });
    }
  }

  /** Читает сведения о выбранном контейнере. Прежние остаются, пока нет новых. */
  async function readProfile(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    const { selected } = stateOf(serverId).lists.containers;
    if (!current || selected === null) return;
    /** Тот же ли контейнер выбран: ответ о прежнем к нему не относится. */
    const wanted = (): boolean => current() && stateOf(serverId).lists.containers.selected === selected;
    cancelRead(loadSlotOf(serverId));
    try {
      const profile = await runOperation<ContainerProfile>("read_container", { serverId, container: selected }, { slot: profileSlotOf(serverId), background: true });
      if (!wanted()) return;
      adopt(serverId, profile.container);
      patch(serverId, { profile, profileError: null });
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error)) return;
      if (error instanceof OperationCancelledError || !wanted()) return;
      if (isContainerFailure(error) && error.reason === "notFound") lose(serverId, "containers", selected);
      else patch(serverId, { profileError: error });
    }
  }

  /** Принимает новое состояние контейнера: строка обновляется сразу, новая добавляется. */
  function adopt(serverId: string, container: Container): void {
    if (!isConnected(serverId)) return;
    const { lists, profile } = stateOf(serverId);
    const items = lists.containers.items ?? [];
    const known = items.some((item) => item.id === container.id);
    patchList(serverId, "containers", { items: lists.containers.items && (known ? items.map((item) => (item.id === container.id ? container : item)) : [...items, container]) });
    if (profile?.container.id === container.id) patch(serverId, { profile: { ...profile, container } });
  }

  /** Убирает из списка запись, которую только что удалили, и снимает с неё выбор. */
  function drop<S extends ResourceSection>(serverId: string, section: S, key: string): void {
    if (!isConnected(serverId)) return;
    const list: ListState<ItemOf[S]> = stateOf(serverId).lists[section];
    if (list.selected === key) select(serverId, section, null);
    patchList(serverId, section, { items: list.items?.filter((item) => keyOf[section](item) !== key) ?? null });
  }

  /** Выбирает запись; `null` снимает выбор. Сведения о контейнере читаются, только если их панель открыта. */
  function select(serverId: string, section: ResourceSection, key: string | null): void {
    if (key !== null && stateOf(serverId).lists[section].selected === key) return;
    patchList(serverId, section, { selected: key });
    if (section !== "containers") return;
    cancelRead(profileSlotOf(serverId));
    patch(serverId, { profile: null, profileError: null, ...(key === null ? { detailsOpen: false } : {}) });
    if (key !== null && stateOf(serverId).detailsOpen) void readProfile(serverId);
  }

  /** Открывает или закрывает панель сведений о выбранном контейнере. */
  function showDetails(serverId: string, open: boolean): void {
    const { detailsOpen, lists } = stateOf(serverId);
    patch(serverId, { detailsOpen: open && lists.containers.selected !== null });
    if (open && !detailsOpen) void readProfile(serverId);
  }

  /** Меняет поиск; список уже на месте, сервер не спрашивается. */
  function search(serverId: string, section: ResourceSection, query: string): void {
    patchList(serverId, section, { query, shown: pageSize });
  }

  /** Меняет отбор контейнеров по состоянию. */
  function setFilter(serverId: string, filter: ContainerFilter): void {
    patch(serverId, { filter });
    patchList(serverId, "containers", { shown: pageSize });
  }

  /** Показывает следующую часть строк. */
  function more(serverId: string, section: ResourceSection): void {
    patchList(serverId, section, { shown: stateOf(serverId).lists[section].shown + pageSize });
  }

  /** Показывает или убирает сообщение об итоге действия. */
  function setNotice(serverId: string, section: ResourceSection, notice: Notice | null): void {
    if (isConnected(serverId)) patchList(serverId, section, { notice });
  }

  /**
   * Отмечает, что действие с записью началось или кончилось. В конце бросается
   * чтение сведений, начатое до итога: оно вернуло бы прежнее состояние поверх
   * нового.
   */
  function setActing(serverId: string, key: string, acting: boolean): void {
    if (!isConnected(serverId)) return;
    if (!acting) cancelRead(profileSlotOf(serverId));
    const next = new Set(stateOf(serverId).acting);
    if (acting) next.add(key);
    else next.delete(key);
    patch(serverId, { acting: next });
  }

  /** Запоминает, что стало с созданием контейнера, или забывает о нём. */
  function setCreation(serverId: string, creation: Creation | null): void {
    if (isConnected(serverId)) patch(serverId, { creation });
  }

  /** Раздел сервера на странице. */
  function enter(serverId: string, section: ResourceSection): void {
    watched.add(slotOf(serverId, section));
  }

  /** Раздел ушёл со страницы: идущие чтения бросаются, чтобы не задержать следующий. */
  function leave(serverId: string, section: ResourceSection): void {
    watched.delete(slotOf(serverId, section));
    cancelRead(slotOf(serverId, section));
    if (section !== "containers") return;
    cancelRead(loadSlotOf(serverId));
    cancelRead(profileSlotOf(serverId));
  }

  /** Чтение по расписанию: список, а у контейнеров — открытые сведения и, когда подошёл срок, нагрузка. */
  async function poll(serverId: string, section: ResourceSection, background: boolean): Promise<void> {
    await read(serverId, section, background);
    if (section !== "containers" || !watched.has(slotOf(serverId, section))) return;
    if (stateOf(serverId).detailsOpen) await readProfile(serverId);
    const { loadAt } = stateOf(serverId);
    if (watched.has(slotOf(serverId, section)) && (loadAt === null || Date.now() - loadAt >= loadPeriodMs)) await readLoad(serverId);
  }

  /** Перечитывает список после действия, если на него смотрят; иначе его прочитает следующий показ. */
  async function refresh(serverId: string, section: ResourceSection): Promise<void> {
    if (!watched.has(slotOf(serverId, section))) return;
    await read(serverId, section, true);
    if (section === "containers" && stateOf(serverId).detailsOpen) await readProfile(serverId);
  }

  // Сеанс закрыт: всё о контейнерах сервера стирается, следующий сеанс начинает с пустого места.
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

  return { stateOf, read, readLoad, readProfile, adopt, drop, select, showDetails, search, setFilter, more, setNotice, setActing, setCreation, enter, leave, poll, refresh };
});
