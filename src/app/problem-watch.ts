/**
 * Когда искать проблемы: у каждого подключённого сервера своё расписание, какая
 * бы вкладка ни была открыта. Чтения одного сервера идут друг за другом: они
 * делят соединение с экранами.
 *
 * Пока окна не видно, чтения реже и ни о чём не спрашивают, а выключенные в
 * настройках не идут вовсе. Таймеры страницы тогда замирают, поэтому время
 * отсчитывают толчки бэкенда.
 */
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { contactOf, recheckMs, type Contact } from "@/features/problems/contact";
import { useMessages } from "@/features/problems/message-store";
import { parts, useProblems } from "@/features/problems/store";
import { systemPeriodMs } from "@/features/problems/summary";
import { useSettings } from "@/features/settings/store";
import { onWatchPulse, setWatchPulse } from "@/shared/api/backend";
import type { ProblemPart } from "@/shared/api/models";
import { operations } from "@/shared/api/operations";
import { sessionOf } from "@/shared/api/sessions";
import type { Operation } from "@/shared/lib/operation-queue";
import type { PollingEnvironment } from "@/shared/lib/polling";
import { useWorkspace } from "./workspace";

const minute = 60_000;
/** Через сколько часть читается снова, считая от конца прежнего чтения. */
export const periods = { system: systemPeriodMs, containers: minute, updates: 30 * minute } as const satisfies Record<ProblemPart, number>;
/** То же, пока нехватка памяти не подтверждена и не снята. */
export const suspiciousPeriodMs = 15_000;
/** Период частых частей, пока окна не видно. */
export const hiddenPeriodMs = 5 * minute;

/** Действия, после которых меняются ответы о пакетах. */
const packageCommands: ReadonlySet<string> = new Set(["run_package_change", "refresh_package_lists"]);

/** От чего зависит, когда читать часть. */
export interface WatchMode {
  visible: boolean;
  /** Проверяются ли серверы, когда окна не видно. */
  whileHidden: boolean;
  /** Памяти, похоже, не хватает, но это ещё не подтверждено. */
  suspicious: boolean;
  contact: Contact;
}

/** Через сколько прочитать часть снова; `null` — сейчас её не читают. */
export function periodFor(part: ProblemPart, { visible, whileHidden, suspicious, contact }: WatchMode): number | null {
  if (!visible && (!whileHidden || part === "updates" || contact.waiting)) return null;
  if (part === "system" && suspicious) return suspiciousPeriodMs;
  if (visible) return periods[part];
  // Одна неудача ещё не потеря связи: вторая проверка идёт раньше обычного.
  return part === "system" && contact.since !== null && !contact.lost ? recheckMs : hiddenPeriodMs;
}

/** Окружение расписания: таймеры и часы. */
export interface WatchEnvironment extends Omit<PollingEnvironment, "visible"> {
  now: () => number;
}

/** Расписание одного сервера. */
export interface ServerWatch {
  start: () => void;
  stop: () => void;
  /** Читает эти части сейчас. Часть, которая уже читается, прочитается ещё раз: её ответ мог устареть. */
  check: (wanted: readonly ProblemPart[]) => void;
  /** Пора ли что-нибудь прочитать: сменились условия или таймер мог замереть. */
  nudge: () => void;
}

/** Создаёт расписание сервера. `read` не бросает ошибок; `periodOf` спрашивают перед каждым решением, `null` — часть сейчас не читают. */
export function createServerWatch(read: (part: ProblemPart) => Promise<void>, periodOf: (part: ProblemPart) => number | null, environment: WatchEnvironment): ServerWatch {
  let active = false;
  let reading = false;
  let timer: number | undefined;
  /** Когда закончилось чтение части; той, что ждёт немедленного чтения, здесь нет. */
  const finished = new Map<ProblemPart, number>();

  /** Сколько ждать до чтения части; ноль и меньше — пора, `Infinity` — её не читают. */
  function waitOf(part: ProblemPart): number {
    const period = periodOf(part);
    if (period === null) return Infinity;
    const at = finished.get(part);
    return at === undefined ? 0 : at + period - environment.now();
  }

  /** Читает ту часть, которой пора, или ждёт ближайшую. */
  function run(): void {
    if (timer !== undefined) environment.clearTimer(timer);
    timer = undefined;
    if (!active || reading) return;
    const due = parts.find((part) => waitOf(part) <= 0);
    if (!due) {
      const wait = Math.min(...parts.map(waitOf));
      if (wait !== Infinity) timer = environment.setTimer(run, wait);
      return;
    }
    reading = true;
    // Отметка ставится до чтения: просьба, пришедшая во время него, её снимет.
    finished.set(due, environment.now());
    void read(due).catch(() => undefined).finally(() => {
      reading = false;
      if (finished.has(due)) finished.set(due, environment.now());
      run();
    });
  }

  return {
    start() {
      active = true;
      run();
    },
    stop() {
      active = false;
      run();
    },
    check(wanted) {
      for (const part of wanted) finished.delete(part);
      run();
    },
    nudge: run,
  };
}

/** Действия, которые закончились между двумя состояниями очереди. */
export function finishedActions(before: readonly Operation[], after: readonly Operation[]): Operation[] {
  return before.filter((operation) => operation.kind !== "read" && operation.state === "running" && operation.serverId !== undefined && !after.some(({ id }) => id === operation.id));
}

/**
 * Следит за всеми подключёнными серверами, пока жив компонент. Возвращает
 * функцию «проверить всё сейчас».
 */
export function useProblemWatch(): { checkAll: () => void } {
  const problems = useProblems();
  const messages = useMessages();
  const settings = useSettings();
  const workspace = useWorkspace();
  /** Расписания по серверам и начало сеанса, для которого каждое заведено. */
  const watches = new Map<string, { openedAt: string; own: ServerWatch }>();
  /** Сколько серверов проверяется: без них толчки не нужны. */
  const watched = ref(0);
  const environment: WatchEnvironment = {
    setTimer: (run, delayMs) => window.setTimeout(run, delayMs),
    clearTimer: (timer) => { window.clearTimeout(timer); },
    now: () => Date.now(),
  };

  /** Видно ли окно. */
  const isVisible = (): boolean => document.visibilityState === "visible";
  /** Проверяются ли серверы, когда окна не видно: пока не выключили, проверяются. */
  const whileHidden = computed(() => settings.watchWhileHidden !== false);

  /** Период части на этом сервере. */
  function periodOf(serverId: string, part: ProblemPart): number | null {
    return periodFor(part, { visible: isVisible(), whileHidden: whileHidden.value, suspicious: problems.stateOf(serverId)?.system.suspicious ?? false, contact: contactOf(messages.contacts, serverId) });
  }

  /** Проверяет сейчас серверы, связь с которыми такова. */
  function checkWhere(wanted: (contact: Contact) => boolean): void {
    for (const [serverId, { own }] of watches) if (wanted(contactOf(messages.contacts, serverId))) own.check(["system"]);
  }

  /**
   * Читает часть признаков сервера. Замолчал один — сразу видно, молчат ли
   * остальные; ответил первый после общего молчания — вернулись ли они.
   */
  async function read(serverId: string, part: ProblemPart): Promise<void> {
    const before = messages.contacts;
    await problems.read(serverId, part, !isVisible());
    const after = messages.contacts;
    if (contactOf(before, serverId).since === null && contactOf(after, serverId).since !== null) checkWhere(({ since }) => since === null);
    if (before.networkSince !== null && after.networkSince === null) checkWhere(({ since }) => since !== null);
  }

  /** Заканчивает слежение за сервером. */
  function forget(serverId: string): void {
    watches.get(serverId)?.own.stop();
    watches.delete(serverId);
    problems.stop(serverId);
  }

  /** Начало открытого сеанса сервера; `null`, если он не подключён. */
  function openedAt(serverId: string): string | null {
    const session = sessionOf(serverId);
    return session?.state === "connected" ? session.connectedAt : null;
  }

  watch(
    () => workspace.tabs.flatMap(({ serverId }) => {
      const at = openedAt(serverId);
      return at === null ? [] : [{ serverId, at }];
    }),
    (connected) => {
      // Новый сеанс того же сервера начинает сначала: прежнее о нём уже забыто.
      for (const [serverId, { openedAt: at }] of [...watches]) if (!connected.some((item) => item.serverId === serverId && item.at === at)) forget(serverId);
      for (const { serverId, at } of connected) {
        if (watches.has(serverId)) continue;
        const own = createServerWatch((part) => read(serverId, part), (part) => periodOf(serverId, part), environment);
        watches.set(serverId, { openedAt: at, own });
        own.start();
      }
      watched.value = watches.size;
    },
    { immediate: true },
  );

  // Действие могло починить сервер или сломать: ждать минуту незачем. Пачка
  // одинаковых (загрузка сотни файлов) проверяется один раз, в конце.
  watch(
    () => operations.value.active,
    (after, before) => {
      for (const { serverId, command } of finishedActions(before, after)) {
        if (serverId === undefined || after.some((operation) => operation.serverId === serverId && operation.command === command)) continue;
        watches.get(serverId)?.own.check(packageCommands.has(command) ? parts : ["system", "containers"]);
      }
    },
  );

  /** Проверяет, не пора ли читать. */
  const nudgeAll = (): void => { for (const { own } of watches.values()) own.nudge(); };
  /** Окно скрыли или показали. Вернувшийся пользователь ответит на вопросы, которых без него не задавали. */
  const onVisibility = (): void => {
    if (isVisible()) messages.onReturn();
    nudgeAll();
  };
  document.addEventListener("visibilitychange", onVisibility);

  // Пока данные не прочитаны, бэкенд просить не о чем: он мог их и не открыть. Отсчёт
  // переживает перезагрузку страницы, поэтому после чтения и «не нужен» говорится вслух.
  // Без толчков проверки идут по таймерам, как при видимом окне: сообщать о сбое незачем.
  watch(() => (workspace.restored ? whileHidden.value && watched.value > 0 : null), (active) => { if (active !== null) void setWatchPulse(active).catch(() => undefined); }, { immediate: true });
  const listening = onWatchPulse(nudgeAll).catch(() => () => undefined);

  onBeforeUnmount(() => {
    document.removeEventListener("visibilitychange", onVisibility);
    void listening.then((stop) => { stop(); });
    if (workspace.restored) void setWatchPulse(false).catch(() => undefined);
    for (const serverId of [...watches.keys()]) forget(serverId);
  });

  return { checkAll: () => { for (const { own } of watches.values()) own.check(parts); } };
}
