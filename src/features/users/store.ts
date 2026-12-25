/**
 * Состояние экрана «Пользователи и группы» по серверам: записи, состояние
 * входа, вкладка, поиск, отбор и выбор. Всё принадлежит одному серверу и
 * одному сеансу: после отключения запись сервера стирается, а ответ,
 * опоздавший к закрытому сеансу, отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { AccountList, AccountLogins } from "@/shared/api/models";
import { cancelRead, reportOutcome, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { needsUser, type AccountFilter, type AccountTab } from "./accounts";

/** Экран одного сервера. Объект каждый раз новый. */
export interface AccountsState {
  /** `null` до первого удачного чтения. */
  list: AccountList | null;
  /** Когда список прочитан, `Date.now()`. */
  readAt: number | null;
  /** Ошибка последнего чтения списка как есть; `null`, если оно удалось. */
  error: unknown;
  reading: boolean;
  /** Ответ о входе; `null`, пока его нет. */
  logins: AccountLogins | null;
  /** Ошибка последнего чтения входа; прежний ответ остаётся. */
  loginsError: unknown;
  readingLogins: boolean;
  tab: AccountTab;
  query: string;
  filter: AccountFilter;
  /** Имена выбранных записей; у каждой вкладки своя. */
  selected: Record<AccountTab, string | null>;
  /** Изменение ещё не кончилось: второе начинать нельзя. */
  acting: boolean;
  notice: Notice | null;
}

const empty: AccountsState = {
  list: null, readAt: null, error: null, reading: false, logins: null, loginsError: null, readingLogins: false,
  tab: "users", query: "", filter: "regular", selected: { users: null, groups: null }, acting: false, notice: null,
};

/** Ячейка чтения списка. */
const slotOf = (serverId: string): string => `accounts:${serverId}`;
/** Ячейка чтения входа: медленный sudo не должен вытеснять список. */
const loginsSlotOf = (serverId: string): string => `account-logins:${serverId}`;

export const useAccounts = defineStore("accounts", () => {
  const states = shallowRef<ReadonlyMap<string, AccountsState>>(new Map());
  /** Серверы, экран которых сейчас на странице. */
  const watched = new Set<string>();
  /** Сколько чтений идёт в ячейке: вытесненное чтение ещё не значит, что читать перестали. */
  const inFlight = new Map<string, number>();

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): AccountsState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<AccountsState>): void {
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
   * Читает пользователей и группы. `background` — экран обновляет показанное
   * сам. Ошибку не бросает: она записывается рядом с прежним списком, который
   * остаётся на месте. Если без пользователя к серверу уже не подключиться,
   * сеанс закрывается: иначе экран сам повторял бы вопрос каждый период.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    const slot = slotOf(serverId);
    patch(serverId, { reading: count(slot, 1) });
    try {
      const list = await runOperation<AccountList>("read_accounts", { serverId }, { slot, background });
      const reading = count(slot, -1);
      if (!current()) return;
      const { users, groups } = stateOf(serverId).selected;
      const selected = {
        users: list.users.some((user) => user.name === users) ? users : null,
        groups: list.groups.some((group) => group.name === groups) ? groups : null,
      };
      patch(serverId, { list, readAt: Date.now(), error: null, reading, selected });
    } catch (error) {
      const reading = count(slot, -1);
      if (!current() || endSessionAfter(serverId, error)) return;
      patch(serverId, error instanceof OperationCancelledError ? { reading } : { error, reading });
    }
  }

  /** Читает состояние входа. Ошибку не бросает; прежний ответ остаётся. */
  async function readLogins(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    const slot = loginsSlotOf(serverId);
    patch(serverId, { readingLogins: count(slot, 1) });
    try {
      const logins = await runOperation<AccountLogins>("read_account_logins", { serverId }, { slot, background: true });
      const readingLogins = count(slot, -1);
      if (current()) patch(serverId, { logins, loginsError: null, readingLogins });
    } catch (error) {
      const readingLogins = count(slot, -1);
      if (!current() || endSessionAfter(serverId, error)) return;
      patch(serverId, error instanceof OperationCancelledError ? { readingLogins } : { loginsError: error, readingLogins });
    }
  }

  /**
   * Перечитывает всё после изменения, если на экран смотрят; иначе это сделает
   * следующий показ. `rootWorked` — изменение прошло, значит, root доступен.
   * Без этого отвергнутый пароль sudo второй раз не отправляется.
   */
  async function refresh(serverId: string, rootWorked: boolean): Promise<void> {
    if (!watched.has(serverId)) return;
    const skip = !rootWorked && needsUser(stateOf(serverId).logins);
    await Promise.all([read(serverId, true), ...(skip ? [] : [readLogins(serverId)])]);
  }

  /** Меняет то, что решает пользователь экрана: вкладку, поиск, отбор. Сервер не спрашивается. */
  function show(serverId: string, change: Partial<Pick<AccountsState, "tab" | "query" | "filter">>): void {
    patch(serverId, change);
  }

  /** Выбирает запись вкладки; `null` снимает выбор. */
  function select(serverId: string, tab: AccountTab, name: string | null): void {
    patch(serverId, { selected: { ...stateOf(serverId).selected, [tab]: name } });
  }

  /** Показывает или убирает сообщение на экране. */
  function setNotice(serverId: string, notice: Notice | null): void {
    if (isConnected(serverId)) patch(serverId, { notice });
  }

  /** Сообщает итог, которого нет в списке операций: на экране, а если с него ушли — в этом списке. */
  function tell(serverId: string, notice: Notice): void {
    if (watched.has(serverId) && isConnected(serverId)) setNotice(serverId, notice);
    else reportOutcome({ serverId, message: notice.text.join(" "), failed: notice.failed });
  }

  /** Отмечает, что изменение началось или кончилось. */
  function setActing(serverId: string, acting: boolean): void {
    if (isConnected(serverId)) patch(serverId, { acting });
  }

  /** Смотрят ли сейчас на экран сервера. */
  function isWatched(serverId: string): boolean {
    return watched.has(serverId);
  }

  /** Экран сервера на странице. */
  function enter(serverId: string): void {
    watched.add(serverId);
  }

  /** Экран сервера ушёл со страницы: идущие чтения бросаются, чтобы не задержать следующий раздел. */
  function leave(serverId: string): void {
    watched.delete(serverId);
    cancelRead(slotOf(serverId));
    cancelRead(loginsSlotOf(serverId));
  }

  // Сеанс закрыт: всё о записях сервера стирается, следующий сеанс начинает с пустого места.
  watch(
    () => [...states.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(states.value);
      for (const serverId of closed) {
        next.delete(serverId);
        inFlight.delete(slotOf(serverId));
        inFlight.delete(loginsSlotOf(serverId));
      }
      states.value = next;
    },
    { flush: "sync" },
  );

  return { stateOf, read, readLogins, refresh, show, select, setNotice, tell, setActing, isWatched, enter, leave };
});
