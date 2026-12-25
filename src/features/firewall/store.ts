/**
 * Состояние экрана «Файрвол» по серверам: что прочитано, поиск и выбранное
 * правило. Всё принадлежит одному серверу и одному сеансу: после отключения
 * запись сервера стирается, а ответ, опоздавший к закрытому сеансу,
 * отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { Firewall, FirewallState } from "@/shared/api/models";
import { cancelRead, reportOutcome, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError } from "@/shared/lib/operation-queue";

/** Экран одного сервера. Объект каждый раз новый. */
export interface FirewallScreenState {
  /** Ответ о файрволе; `null` до первого удачного чтения. */
  found: FirewallState | null;
  /** Когда он прочитан, `Date.now()`. */
  readAt: number | null;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  reading: boolean;
  query: string;
  /** Текст выбранного правила. */
  selected: string | null;
  /** Изменение файрвола ещё не кончилось: второе начинать нельзя. */
  acting: boolean;
  notice: Notice | null;
}

const empty: FirewallScreenState = { found: null, readAt: null, error: null, reading: false, query: "", selected: null, acting: false, notice: null };

/** Ячейка чтения состояния. */
const slotOf = (serverId: string): string => `firewall:${serverId}`;

/** Прочитанный файрвол; `null`, если его нет или его состояние неизвестно. */
export function knownFirewall({ found }: FirewallScreenState): Firewall | null {
  return found?.status === "read" ? found.firewall : null;
}

export const useFirewall = defineStore("firewall", () => {
  const states = shallowRef<ReadonlyMap<string, FirewallScreenState>>(new Map());
  /** Серверы, экран которых сейчас на странице. */
  const watched = new Set<string>();
  /** Сколько чтений сервера идёт: вытесненное чтение ещё не значит, что читать перестали. */
  const inFlight = new Map<string, number>();

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): FirewallScreenState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<FirewallScreenState>): void {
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
   * Читает состояние файрвола. `background` — экран обновляет показанное сам.
   * Ошибку не бросает: она записывается рядом с прежним ответом, который
   * остаётся на месте. Если без пользователя к серверу уже не подключиться,
   * сеанс закрывается: иначе экран сам повторял бы вопрос каждый период.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    patch(serverId, { reading: count(serverId, 1) });
    try {
      const found = await runOperation<FirewallState>("read_firewall", { serverId }, { slot: slotOf(serverId), background });
      const reading = count(serverId, -1);
      if (!current()) return;
      const { selected } = stateOf(serverId);
      const kept = found.status === "read" && found.firewall.rules.some((rule) => rule.id === selected);
      patch(serverId, { found, readAt: Date.now(), error: null, reading, selected: kept ? selected : null });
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

  /** Выбирает правило; `null` снимает выбор. */
  function select(serverId: string, id: string | null): void {
    patch(serverId, { selected: id });
  }

  /** Меняет поиск; правила уже на месте, сервер не спрашивается. */
  function search(serverId: string, query: string): void {
    patch(serverId, { query });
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

  /** Отмечает, что изменение файрвола началось или кончилось. */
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

  /** Экран сервера ушёл со страницы: идущее чтение бросается, чтобы не задержать следующий раздел. */
  function leave(serverId: string): void {
    watched.delete(serverId);
    cancelRead(slotOf(serverId));
  }

  // Сеанс закрыт: всё о файрволе сервера стирается, следующий сеанс начинает с пустого места.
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

  return { stateOf, read, refresh, select, search, setNotice, tell, setActing, isWatched, enter, leave };
});
