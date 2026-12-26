/**
 * Состояние экрана «Пакеты» по серверам: что прочитано, список, поиск,
 * выбранный пакет, открытый план и изменение, которого приложение не
 * дождалось. Всё принадлежит одному серверу и одному сеансу: после отключения
 * запись сервера стирается, а ответ, опоздавший к закрытому сеансу,
 * отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { PackageChange, PackageDetails, PackagePlan, PackageSearch, PackageState } from "@/shared/api/models";
import { cancelRead, reportOutcome, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { pageSize, shortestQuery, type PackageTab } from "./packages";

/** Изменение и план, о котором спрашивают или исхода которого ждут. */
export interface PlannedChange {
  change: PackageChange;
  plan: PackagePlan;
}

/** Экран одного сервера. Объект каждый раз новый. */
export interface PackagesScreenState {
  /** Состояние пакетов; `null` до первого удачного чтения. */
  packages: PackageState | null;
  /** Когда оно прочитано, `Date.now()`. */
  readAt: number | null;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  reading: boolean;
  tab: PackageTab;
  /** Поиск каждого списка свой: репозитории спрашивают сервер. */
  queries: Readonly<Record<PackageTab, string>>;
  /** Найденное в репозиториях; `null`, пока искать нечего или ответа нет. */
  found: PackageSearch | null;
  /** Запрос, на который отвечает `found`: поле могло уже измениться. */
  foundFor: string | null;
  searching: boolean;
  searchError: unknown;
  /** Сколько строк таблицы показано. */
  shown: number;
  /** Имя выбранного пакета. */
  selected: string | null;
  /** Сведения о нём; `null`, пока не прочитаны. */
  details: PackageDetails | null;
  detailsError: unknown;
  /** Сервер составляет план. */
  planning: boolean;
  /** План, на который ждут согласия; `changed` — прежний план устарел. */
  question: (PlannedChange & { changed: boolean }) | null;
  /** Изменение ещё не кончилось: второе начинать нельзя. */
  acting: boolean;
  /** Изменение, которого приложение не дождалось: исход узнаётся чтением. */
  awaited: PlannedChange | null;
  notice: Notice | null;
  /** Изменение, о котором просит другой раздел: экран спросит о нём при показе. */
  proposed: PackageChange | null;
}

const empty: PackagesScreenState = {
  packages: null, readAt: null, error: null, reading: false,
  tab: "upgrades", queries: { upgrades: "", installed: "", repositories: "" }, found: null, foundFor: null, searching: false, searchError: null, shown: pageSize,
  selected: null, details: null, detailsError: null,
  planning: false, question: null, acting: false, awaited: null, notice: null, proposed: null,
};

/** Ячейки чтений сервера: список, поиск и сведения не вытесняют друг друга. */
const slotOf = (serverId: string): string => `packages:${serverId}`;
const searchSlotOf = (serverId: string): string => `packages-search:${serverId}`;
const detailsSlotOf = (serverId: string): string => `packages-details:${serverId}`;

export const usePackages = defineStore("packages", () => {
  const states = shallowRef<ReadonlyMap<string, PackagesScreenState>>(new Map());
  /** Серверы, экран которых сейчас на странице. */
  const watched = new Set<string>();
  /** Сколько чтений сервера идёт: вытесненное чтение ещё не значит, что читать перестали. */
  const inFlight = new Map<string, number>();
  /** Последний поиск и последнее чтение сведений каждого сервера, по ячейке. */
  const turns = new Map<string, symbol>();

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): PackagesScreenState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<PackagesScreenState>): void {
    states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
  }

  /** То же, но только пока сеанс открыт: закрытый ничего не помнит. */
  function patchOpen(serverId: string, change: Partial<PackagesScreenState>): void {
    if (isConnected(serverId)) patch(serverId, change);
  }

  /** Меняет счёт идущих чтений сервера и возвращает, идёт ли ещё хоть одно. */
  function count(serverId: string, change: 1 | -1): boolean {
    const left = Math.max(0, (inFlight.get(serverId) ?? 0) + change);
    inFlight.set(serverId, left);
    return left > 0;
  }

  /** Начинает чтение ячейки и возвращает проверку «не начато ли с тех пор другое». */
  function takeTurn(slot: string): () => boolean {
    const turn = Symbol(slot);
    turns.set(slot, turn);
    return () => turns.get(slot) === turn;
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
   * Читает состояние пакетов. `background` — экран обновляет показанное сам.
   * Ошибку не бросает: она записывается рядом с прежним ответом. Если без
   * пользователя к серверу уже не подключиться, сеанс закрывается: иначе экран
   * сам повторял бы вопрос каждый период.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    patch(serverId, { reading: count(serverId, 1) });
    try {
      const packages = await runOperation<PackageState>("read_packages", { serverId }, { slot: slotOf(serverId), background });
      const reading = count(serverId, -1);
      if (current()) patch(serverId, { packages, readAt: Date.now(), error: null, reading });
    } catch (error) {
      const reading = count(serverId, -1);
      if (!current() || endSessionAfter(serverId, error)) return;
      patch(serverId, error instanceof OperationCancelledError ? { reading } : { error, reading });
    }
  }

  /** Перечитывает состояние, если на экран смотрят; иначе его прочитает следующий показ. */
  async function refresh(serverId: string): Promise<void> {
    if (watched.has(serverId)) await read(serverId, true);
  }

  /** Переключает список. Выбор остаётся: пакет может быть в обоих. */
  function setTab(serverId: string, tab: PackageTab): void {
    patch(serverId, { tab, shown: pageSize });
  }

  /** Меняет поиск показанного списка. Репозитории отвечают после `findInRepositories`. */
  function search(serverId: string, query: string): void {
    const { tab, queries } = stateOf(serverId);
    patch(serverId, { queries: { ...queries, [tab]: query }, shown: pageSize });
  }

  /**
   * Ищет в репозиториях то, что введено сейчас. Новый поиск вытесняет прежний,
   * и ответ на прежний запрос не показывается. Отменённый пользователем поиск —
   * неудача: иначе экран сказал бы, что ничего не нашлось.
   */
  async function findInRepositories(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    const query = stateOf(serverId).queries.repositories.trim();
    const latest = takeTurn(searchSlotOf(serverId));
    cancelRead(searchSlotOf(serverId));
    if (query.length < shortestQuery) {
      patch(serverId, { found: null, foundFor: null, searching: false, searchError: null });
      return;
    }
    /** Тот ли запрос ещё в поле. */
    const wanted = (): boolean => current() && latest() && stateOf(serverId).queries.repositories.trim() === query;
    patch(serverId, { searching: true, searchError: null });
    try {
      const found = await runOperation<PackageSearch>("search_packages", { serverId, query }, { slot: searchSlotOf(serverId), background: true });
      if (wanted()) patch(serverId, { found, foundFor: query, searching: false, searchError: null });
    } catch (error) {
      if (!wanted() || endSessionAfter(serverId, error)) return;
      patch(serverId, { found: null, foundFor: null, searching: false, searchError: error });
    }
  }

  /** Показывает следующую часть строк. */
  function more(serverId: string): void {
    patch(serverId, { shown: stateOf(serverId).shown + pageSize });
  }

  /**
   * Выбирает пакет и читает сведения о нём; `null` снимает выбор. Повторный
   * выбор перечитывает сведения, только если их нет и никто их не читает.
   */
  function select(serverId: string, name: string | null): void {
    const { selected, details, detailsError } = stateOf(serverId);
    if (name !== null && selected === name && !detailsError && (details || turns.has(detailsSlotOf(serverId)))) return;
    turns.delete(detailsSlotOf(serverId));
    cancelRead(detailsSlotOf(serverId));
    patch(serverId, { selected: name, details: null, detailsError: null });
    if (name !== null) void readDetails(serverId, name);
  }

  /** Читает сведения о выбранном пакете. Ответ о прежнем к нему не относится. */
  async function readDetails(serverId: string, name: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    const latest = takeTurn(detailsSlotOf(serverId));
    const wanted = (): boolean => current() && latest() && stateOf(serverId).selected === name;
    try {
      const details = await runOperation<PackageDetails>("read_package", { serverId, name }, { slot: detailsSlotOf(serverId), background: true, subject: name });
      if (wanted()) patch(serverId, { details, detailsError: null });
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error)) return;
      if (wanted()) patch(serverId, { detailsError: error });
    }
  }

  /** Показывает или убирает сообщение на экране. */
  function setNotice(serverId: string, notice: Notice | null): void {
    patchOpen(serverId, { notice });
  }

  /** Сообщает итог, которого нет в списке операций: на экране, а если с него ушли — в этом списке. */
  function tell(serverId: string, notice: Notice): void {
    if (watched.has(serverId) && isConnected(serverId)) setNotice(serverId, notice);
    else reportOutcome({ serverId, message: notice.text.join(" "), failed: notice.failed });
  }

  /** Отмечает, что сервер составляет план, спрашивает согласие, меняет пакеты или работает без приложения. */
  function setProgress(serverId: string, change: Partial<Pick<PackagesScreenState, "planning" | "question" | "acting" | "awaited">>): void {
    patchOpen(serverId, change);
  }

  /** Запоминает изменение, о котором просит другой раздел. Вызывается до показа экрана. */
  function propose(serverId: string, change: PackageChange): void {
    patchOpen(serverId, { proposed: change });
  }

  /** Отдаёт такое изменение один раз; `null`, если никто ни о чём не просил. */
  function takeProposed(serverId: string): PackageChange | null {
    const { proposed } = stateOf(serverId);
    if (proposed) patch(serverId, { proposed: null });
    return proposed;
  }

  /** Смотрят ли сейчас на экран сервера. */
  function isWatched(serverId: string): boolean {
    return watched.has(serverId);
  }

  /**
   * Экран сервера на странице. Поиск и сведения, брошенные при уходе с него,
   * читаются заново: в поле и в выборе они остались.
   */
  function enter(serverId: string): void {
    watched.add(serverId);
    const { selected, details, detailsError, queries, foundFor } = stateOf(serverId);
    if (selected !== null && !details && !detailsError) void readDetails(serverId, selected);
    const query = queries.repositories.trim();
    if (query.length < shortestQuery || foundFor === query) return;
    patch(serverId, { found: null, foundFor: null });
    void findInRepositories(serverId);
  }

  /**
   * Экран сервера ушёл со страницы: идущие чтения бросаются, чтобы не задержать
   * следующий раздел, а план без вопроса ничего не значит.
   */
  function leave(serverId: string): void {
    watched.delete(serverId);
    for (const slotFor of [slotOf, searchSlotOf, detailsSlotOf]) {
      const slot = slotFor(serverId);
      turns.delete(slot);
      cancelRead(slot);
    }
    if (states.value.has(serverId)) patch(serverId, { question: null, searching: false });
  }

  // Сеанс закрыт: всё о пакетах сервера стирается, следующий сеанс начинает с пустого места.
  watch(
    () => [...states.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(states.value);
      for (const serverId of closed) {
        next.delete(serverId);
        inFlight.delete(serverId);
        turns.delete(searchSlotOf(serverId));
        turns.delete(detailsSlotOf(serverId));
      }
      states.value = next;
    },
    { flush: "sync" },
  );

  return { stateOf, read, refresh, setTab, search, findInRepositories, more, select, setNotice, tell, setProgress, propose, takeProposed, isWatched, enter, leave };
});
