/**
 * Состояние экрана «Службы» по серверам: список, поиск, отбор, выбранная
 * служба и сведения о ней. Всё принадлежит одному серверу и одному сеансу:
 * после отключения запись сервера стирается, а ответ, опоздавший к закрытому
 * сеансу или к прежней службе, отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { ServiceList, ServiceProfile, ServiceUnit } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { isServiceFailure } from "@/shared/lib/service-failure";
import { pageSize, type UnitFilter } from "./units";

/** Сообщение на экране: итог действия абзацами. */
export interface ServiceNotice {
  text: readonly string[];
  failed: boolean;
}

/** Службы одного сервера. Объект каждый раз новый. */
export interface ServicesState {
  /** Все службы сервера; `null` до первого удачного чтения. */
  units: readonly ServiceUnit[] | null;
  truncated: boolean;
  /** Когда список прочитан, `Date.now()`. */
  readAt: number | null;
  /** Ошибка последнего чтения списка как есть; `null`, если оно удалось. */
  error: unknown;
  /** Идёт чтение списка. */
  reading: boolean;
  query: string;
  filter: UnitFilter;
  /** Сколько строк таблицы показано. */
  shown: number;
  /** Имя выбранной службы. */
  selected: string | null;
  /** Сведения о выбранной службе; `null`, пока не прочитаны. */
  profile: ServiceProfile | null;
  /** Ошибка чтения сведений как есть. */
  profileError: unknown;
  /** Открыта ли панель сведений. */
  detailsOpen: boolean;
  /** Службы, действие с которыми ещё не кончилось. */
  acting: ReadonlySet<string>;
  /**
   * Экземпляры шаблонов (`имя@что-то.service`), с которыми действовали на этом
   * экране. Остановленный экземпляр systemd выгружает, и без отдельной просьбы
   * он пропал бы из списка: запустить его снова было бы нельзя.
   */
  kept: readonly string[];
  notice: ServiceNotice | null;
}

const empty: ServicesState = {
  units: null, truncated: false, readAt: null, error: null, reading: false,
  query: "", filter: "all", shown: pageSize,
  selected: null, profile: null, profileError: null, detailsOpen: false,
  acting: new Set(), kept: [], notice: null,
};

/** Ячейки чтений сервера: список и сведения не вытесняют друг друга. */
const slotOf = (serverId: string): string => `services:${serverId}`;
const profileSlotOf = (serverId: string): string => `services-profile:${serverId}`;

export const useServices = defineStore("services", () => {
  const states = shallowRef<ReadonlyMap<string, ServicesState>>(new Map());
  /** Серверы, экран которых сейчас на странице. */
  const watched = new Set<string>();
  /** Сколько чтений списка сервера идёт: вытесненное чтение ещё не значит, что читать перестали. */
  const inFlight = new Map<string, number>();

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): ServicesState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<ServicesState>): void {
    states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
  }

  /** Меняет счёт идущих чтений сервера и возвращает, идёт ли ещё хоть одно. */
  function count(serverId: string, change: 1 | -1): boolean {
    const left = Math.max(0, (inFlight.get(serverId) ?? 0) + change);
    inFlight.set(serverId, left);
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
   * Читает все службы сервера. `background` — экран обновляет показанное сам.
   * Ошибку не бросает: она записывается рядом с прежним списком, который
   * остаётся на месте. Если без пользователя к серверу уже не подключиться,
   * сеанс закрывается: иначе экран сам повторял бы вопрос каждый период.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    patch(serverId, { reading: count(serverId, 1) });
    try {
      const list = await runOperation<ServiceList>("list_services", { serverId, keep: stateOf(serverId).kept }, { slot: slotOf(serverId), background });
      const reading = count(serverId, -1);
      if (!current()) return;
      patch(serverId, { units: list.units, truncated: list.truncated, readAt: Date.now(), error: null, reading });
      const { selected } = stateOf(serverId);
      if (selected !== null && !list.units.some((unit) => unit.name === selected)) lose(serverId, selected);
    } catch (error) {
      const reading = count(serverId, -1);
      if (!current() || endSessionAfter(serverId, error)) return;
      patch(serverId, error instanceof OperationCancelledError ? { reading } : { error, reading });
    }
  }

  /** Выбранной службы на сервере больше нет: выбор снимается, и об этом сказано. */
  function lose(serverId: string, name: string): void {
    select(serverId, null);
    setNotice(serverId, { text: [i18n.global.t("services.outcome.gone", { name })], failed: false });
  }

  /**
   * Читает сведения о выбранной службе. Прежние остаются на месте, пока нет новых.
   * `scheduled` — чтение по расписанию: ради него журнал от root не читают, потому
   * что каждое такое чтение остаётся записью sudo в журнале сервера.
   */
  async function readProfile(serverId: string, scheduled = false): Promise<void> {
    const current = sessionCheck(serverId);
    const { selected } = stateOf(serverId);
    if (!current || selected === null) return;
    /** Та же ли служба выбрана: ответ о прежней к ней не относится. */
    const wanted = (): boolean => current() && stateOf(serverId).selected === selected;
    try {
      const profile = await runOperation<ServiceProfile>("read_service", { serverId, service: selected, wholeJournal: !scheduled }, { slot: profileSlotOf(serverId), background: true, subject: selected });
      if (wanted()) adopt(serverId, profile);
    } catch (error) {
      if (!current() || endSessionAfter(serverId, error)) return;
      if (error instanceof OperationCancelledError || !wanted()) return;
      if (isServiceFailure(error) && error.reason === "notFound") lose(serverId, selected);
      else patch(serverId, { profileError: error });
    }
  }

  /**
   * Принимает прочитанные сведения о службе: строка списка обновляется сразу,
   * а панель — если выбрана эта служба.
   */
  function adopt(serverId: string, profile: ServiceProfile): void {
    const state = stateOf(serverId);
    const { unit } = profile;
    // Записи, прочитанные от root, чтение по расписанию не заменяет неполными.
    const known = state.profile;
    const keepsJournal = profile.journalPartial && known?.unit.name === unit.name && !known.journalPartial;
    const shown = keepsJournal ? { ...profile, journal: known.journal, journalPartial: false } : profile;
    patch(serverId, {
      units: state.units?.map((listed) => (listed.name === unit.name ? unit : listed)) ?? null,
      ...(state.selected === unit.name ? { profile: shown, profileError: null } : {}),
    });
  }

  /** Выбирает службу и читает сведения о ней; `null` снимает выбор и закрывает сведения. */
  function select(serverId: string, name: string | null): void {
    if (name !== null && stateOf(serverId).selected === name) return;
    cancelRead(profileSlotOf(serverId));
    patch(serverId, { selected: name, profile: null, profileError: null, ...(name === null ? { detailsOpen: false } : {}) });
    if (name !== null) void readProfile(serverId);
  }

  /**
   * Открывает или закрывает панель сведений о выбранной службе. Пока панель
   * закрыта, сведения не обновляются, поэтому при открытии они перечитываются.
   */
  function showDetails(serverId: string, open: boolean): void {
    const { selected, detailsOpen, profile } = stateOf(serverId);
    patch(serverId, { detailsOpen: open && selected !== null });
    if (open && !detailsOpen && profile) void readProfile(serverId);
  }

  /** Меняет поиск; список уже на месте, сервер не спрашивается. */
  function search(serverId: string, query: string): void {
    patch(serverId, { query, shown: pageSize });
  }

  /** Меняет отбор по состоянию. */
  function setFilter(serverId: string, filter: UnitFilter): void {
    patch(serverId, { filter, shown: pageSize });
  }

  /** Показывает следующую часть строк. */
  function more(serverId: string): void {
    patch(serverId, { shown: stateOf(serverId).shown + pageSize });
  }

  /** Показывает или убирает сообщение об итоге действия. */
  function setNotice(serverId: string, notice: ServiceNotice | null): void {
    if (isConnected(serverId)) patch(serverId, { notice });
  }

  /**
   * Отмечает, что действие со службой началось или кончилось. В конце
   * бросается чтение сведений о ней, начатое до итога: оно вернуло бы прежнее
   * состояние поверх нового.
   */
  function setActing(serverId: string, name: string, acting: boolean): void {
    if (!isConnected(serverId)) return;
    const { selected, kept } = stateOf(serverId);
    if (!acting && selected === name) cancelRead(profileSlotOf(serverId));
    const next = new Set(stateOf(serverId).acting);
    if (acting) next.add(name);
    else next.delete(name);
    patch(serverId, { acting: next, kept: name.includes("@") && !kept.includes(name) ? [...kept, name] : kept });
  }

  /** Экран сервера на странице. */
  function enter(serverId: string): void {
    watched.add(serverId);
  }

  /** Экран сервера ушёл со страницы: идущие чтения бросаются, чтобы не задержать следующий раздел. */
  function leave(serverId: string): void {
    watched.delete(serverId);
    cancelRead(slotOf(serverId));
    cancelRead(profileSlotOf(serverId));
  }

  /** Чтение по расписанию: список и, если панель открыта, сведения. */
  async function poll(serverId: string, background: boolean): Promise<void> {
    await read(serverId, background);
    if (watched.has(serverId) && (stateOf(serverId).detailsOpen || stateOf(serverId).profile === null)) await readProfile(serverId, background && stateOf(serverId).profile !== null);
  }

  /** Перечитывает список после действия, если на экран смотрят; иначе его прочитает следующий показ. */
  async function refresh(serverId: string): Promise<void> {
    if (watched.has(serverId)) await read(serverId, true);
  }

  // Сеанс закрыт: всё о службах сервера стирается, следующий сеанс начинает с пустого места.
  watch(
    () => [...states.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(states.value);
      for (const serverId of closed) {
        next.delete(serverId);
        inFlight.delete(serverId);
      }
      states.value = next;
    },
    { flush: "sync" },
  );

  return { stateOf, read, readProfile, adopt, select, showDetails, search, setFilter, more, setNotice, setActing, enter, leave, poll, refresh };
});
