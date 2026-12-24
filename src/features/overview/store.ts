/**
 * Состояние обзора по серверам: последние сведения, время их чтения, история
 * для графиков и ошибка последнего чтения. Всё принадлежит одному серверу и
 * одному сеансу: после отключения запись сервера стирается, а ответ,
 * опоздавший к закрытому сеансу, отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { ServerOverview } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { appendGap, appendSample, sampleOf, type Sample } from "./metrics";

/** Обзор одного сервера. Объект каждый раз новый. */
export interface OverviewState {
  /** Последние удачно прочитанные сведения; `null` до первого чтения. */
  overview: ServerOverview | null;
  /** Когда они прочитаны, `Date.now()`. */
  readAt: number | null;
  /**
   * Загрузка процессора показанных сведений, проценты: по разнице счётчиков с
   * прошлым чтением или короткий замер. `null` — сервер её не сообщил.
   */
  cpuPercent: number | null;
  /** Точки для графиков, старые в начале. */
  history: readonly Sample[];
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  /** Идёт чтение. */
  reading: boolean;
}

const empty: OverviewState = { overview: null, readAt: null, cpuPercent: null, history: [], error: null, reading: false };

/** Ячейка чтения обзора: у каждого сервера своя. */
const slotOf = (serverId: string): string => `overview:${serverId}`;

export const useOverview = defineStore("overview", () => {
  const states = shallowRef<ReadonlyMap<string, OverviewState>>(new Map());
  /** Сколько чтений сервера сейчас идёт: вытесненное чтение ещё не значит, что читать перестали. */
  const inFlight = new Map<string, number>();

  /** Обзор сервера; `null`, если его ещё не читали или сеанс закрыт. */
  function stateOf(serverId: string): OverviewState | null {
    return states.value.get(serverId) ?? null;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<OverviewState>): void {
    const next = new Map(states.value);
    next.set(serverId, { ...(next.get(serverId) ?? empty), ...change });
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
   * Читает обзор сервера. `background` — экран обновляет показанное сам, а не
   * по просьбе пользователя. Ничего не делает, если сеанс сервера не открыт.
   * Ошибку не бросает: она записывается рядом с прежними сведениями, которые
   * остаются на месте. Новое чтение того же сервера вытесняет прежнее. Если
   * без пользователя к серверу уже не подключиться, сеанс закрывается: иначе
   * обзор сам повторял бы вопрос или отклонённый вход каждый период.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const session = sessionOf(serverId);
    if (session?.state !== "connected") return;
    const openedAt = session.connectedAt;
    /** Тот же ли сеанс открыт: ответ к закрытому или к новому сеансу не относится. */
    const current = (): boolean => {
      const now = sessionOf(serverId);
      return now?.state === "connected" && now.connectedAt === openedAt;
    };
    patch(serverId, { reading: count(serverId, 1) });
    try {
      const overview = await runOperation<ServerOverview>("get_overview", { serverId }, { slot: slotOf(serverId), background });
      const reading = count(serverId, -1);
      if (!current()) return;
      const before = stateOf(serverId);
      const at = Date.now();
      const previous = before?.overview && before.readAt !== null ? { ticks: before.overview.cpu.ticks, at: before.readAt } : null;
      const sample = sampleOf(overview, previous, at);
      patch(serverId, { overview, readAt: at, cpuPercent: sample.cpu, history: appendSample(before?.history ?? [], sample), error: null, reading });
    } catch (error) {
      const reading = count(serverId, -1);
      if (!current() || endSessionAfter(serverId, error)) return;
      // Чтение вытеснено более новым или отменено в списке операций: сбоем это не считается.
      if (error instanceof OperationCancelledError) patch(serverId, { reading });
      else patch(serverId, { error, history: appendGap(stateOf(serverId)?.history ?? [], Date.now()), reading });
    }
  }

  /**
   * Бросает идущее чтение сервера: на обзор больше не смотрят. Соединение у
   * экранов сервера одно, и зависшее чтение задержало бы следующий раздел.
   */
  function stop(serverId: string): void {
    cancelRead(slotOf(serverId));
  }

  // Сеанс закрыт: сведения и история сервера стираются, следующий сеанс начинает с пустого места.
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

  return { stateOf, read, stop };
});
