/**
 * Состояние экрана «Cron» по серверам: список, поиск, отбор и выбранная задача.
 * Всё принадлежит одному серверу и одному сеансу: после отключения запись
 * сервера стирается, а ответ, опоздавший к закрытому сеансу, отбрасывается.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { CronJob, CronList } from "@/shared/api/models";
import { cancelRead, reportOutcome, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { normalSchedule, type JobFilter } from "./jobs";

/** Задачи одного сервера. Объект каждый раз новый. */
export interface CronState {
  /** `null` до первого удачного чтения. */
  list: CronList | null;
  /** Когда список прочитан, `Date.now()`. */
  readAt: number | null;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  reading: boolean;
  query: string;
  filter: JobFilter;
  /** Идентификатор выбранной задачи. */
  selected: string | null;
  /** Задачи, действие с которыми ещё не кончилось. */
  acting: ReadonlySet<string>;
  notice: Notice | null;
}

const empty: CronState = {
  list: null, readAt: null, error: null, reading: false,
  query: "", filter: "all", selected: null, acting: new Set(), notice: null,
};

/** Ячейка чтения сервера. */
const slotOf = (serverId: string): string => `cron:${serverId}`;

/** Задачи пользователя в порядке crontab. */
export function ownJobs(list: CronList | null): CronJob[] {
  return list?.jobs.filter((job) => job.origin.kind === "user") ?? [];
}

export const useCron = defineStore("cron", () => {
  const states = shallowRef<ReadonlyMap<string, CronState>>(new Map());
  /** Серверы, экран которых сейчас на странице. */
  const watched = new Set<string>();
  /** Сколько чтений сервера идёт: вытесненное чтение ещё не значит, что читать перестали. */
  const inFlight = new Map<string, number>();

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): CronState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<CronState>): void {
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
   * Читает задачи сервера. `background` — экран обновляет показанное сам.
   * Ошибку не бросает: она записывается рядом с прежним списком, который
   * остаётся на месте. Если без пользователя к серверу уже не подключиться,
   * сеанс закрывается: иначе экран сам повторял бы вопрос каждый период.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    patch(serverId, { reading: count(serverId, 1) });
    try {
      const list = await runOperation<CronList>("list_cron_jobs", { serverId }, { slot: slotOf(serverId), background });
      const reading = count(serverId, -1);
      if (!current()) return;
      const { selected } = stateOf(serverId);
      patch(serverId, { list, readAt: Date.now(), error: null, reading, selected: list.jobs.some((job) => job.id === selected) ? selected : null });
    } catch (error) {
      const reading = count(serverId, -1);
      if (!current() || endSessionAfter(serverId, error)) return;
      patch(serverId, error instanceof OperationCancelledError ? { reading } : { error, reading });
    }
  }

  /** Перечитывает список после записи, если на экран смотрят; иначе его прочитает следующий показ. */
  async function refresh(serverId: string): Promise<void> {
    if (watched.has(serverId)) await read(serverId, true);
  }

  /**
   * Выбирает задачу после записи: её строка изменилась, а с ней и
   * идентификатор. Ищется строка с таким же содержимым; из одинаковых — та, что
   * стоит на прежнем месте, а без него последняя.
   */
  function follow(serverId: string, wanted: { schedule: string; command: string }, place: number | null): void {
    const own = ownJobs(stateOf(serverId).list);
    const same = (job: CronJob | undefined): boolean => job?.command === wanted.command.trim() && normalSchedule(wanted.schedule) === job.schedule;
    const atPlace = place === null ? undefined : own[place];
    const found = same(atPlace) ? atPlace : own.filter(same).at(-1);
    if (found) select(serverId, found.id);
  }

  /** Выбирает задачу; `null` снимает выбор. */
  function select(serverId: string, id: string | null): void {
    patch(serverId, { selected: id });
  }

  /** Меняет поиск; список уже на месте, сервер не спрашивается. */
  function search(serverId: string, query: string): void {
    patch(serverId, { query });
  }

  /** Меняет отбор. */
  function setFilter(serverId: string, filter: JobFilter): void {
    patch(serverId, { filter });
  }

  /** Показывает или убирает сообщение на экране. */
  function setNotice(serverId: string, notice: Notice | null): void {
    if (isConnected(serverId)) patch(serverId, { notice });
  }

  /** Сообщает итог, которого нет в списке операций: на экране, а если с него ушли — в этом списке. */
  function tell(serverId: string, message: string): void {
    if (watched.has(serverId)) setNotice(serverId, { text: [message], failed: true });
    else reportOutcome({ serverId, message, failed: true });
  }

  /** Отмечает, что действие с задачей началось или кончилось. */
  function setActing(serverId: string, id: string, acting: boolean): void {
    if (!isConnected(serverId)) return;
    const next = new Set(stateOf(serverId).acting);
    if (acting) next.add(id);
    else next.delete(id);
    patch(serverId, { acting: next });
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

  // Сеанс закрыт: всё о задачах сервера стирается, следующий сеанс начинает с пустого места.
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

  return { stateOf, read, refresh, follow, select, search, setFilter, setNotice, tell, setActing, enter, leave };
});
