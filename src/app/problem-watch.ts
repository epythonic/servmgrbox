/**
 * Когда искать проблемы: у каждого подключённого сервера своё расписание, какая
 * бы вкладка ни была открыта. Чтения одного сервера идут друг за другом: они
 * делят соединение с экранами. Пока окна не видно, чтений нет.
 */
import { onBeforeUnmount, watch } from "vue";
import { parts, useProblems } from "@/features/problems/store";
import { systemPeriodMs } from "@/features/problems/summary";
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

/** Действия, после которых меняются ответы о пакетах. */
const packageCommands: ReadonlySet<string> = new Set(["run_package_change", "refresh_package_lists"]);

/** Окружение расписания: видимость окна, таймеры и часы. */
export interface WatchEnvironment extends PollingEnvironment {
  now: () => number;
}

/** Расписание одного сервера. */
export interface ServerWatch {
  start: () => void;
  stop: () => void;
  /** Читает эти части сейчас. Часть, которая уже читается, прочитается ещё раз: её ответ мог устареть. */
  check: (wanted: readonly ProblemPart[]) => void;
  visibilityChanged: () => void;
}

/** Создаёт расписание сервера. `read` не бросает ошибок; `periodOf` спрашивают после каждого чтения. */
export function createServerWatch(read: (part: ProblemPart) => Promise<void>, periodOf: (part: ProblemPart) => number, environment: WatchEnvironment): ServerWatch {
  let active = false;
  let reading = false;
  let timer: number | undefined;
  /** Когда закончилось чтение части; той, что ждёт немедленного чтения, здесь нет. */
  const finished = new Map<ProblemPart, number>();

  /** Сколько ждать до чтения части; ноль и меньше — пора. */
  function waitOf(part: ProblemPart): number {
    const at = finished.get(part);
    return at === undefined ? 0 : at + periodOf(part) - environment.now();
  }

  /** Читает ту часть, которой пора, или ждёт ближайшую. */
  function run(): void {
    if (timer !== undefined) environment.clearTimer(timer);
    timer = undefined;
    if (!active || reading || !environment.visible()) return;
    const due = parts.find((part) => waitOf(part) <= 0);
    if (!due) {
      timer = environment.setTimer(run, Math.min(...parts.map(waitOf)));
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
    visibilityChanged: run,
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
  const workspace = useWorkspace();
  /** Расписания по серверам и начало сеанса, для которого каждое заведено. */
  const watches = new Map<string, { openedAt: string; own: ServerWatch }>();
  const environment: WatchEnvironment = {
    visible: () => document.visibilityState === "visible",
    setTimer: (run, delayMs) => window.setTimeout(run, delayMs),
    clearTimer: (timer) => { window.clearTimeout(timer); },
    now: () => Date.now(),
  };

  /** Период части на этом сервере. */
  function periodOf(serverId: string, part: ProblemPart): number {
    return part === "system" && problems.stateOf(serverId)?.system.suspicious ? suspiciousPeriodMs : periods[part];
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
        const own = createServerWatch((part) => problems.read(serverId, part), (part) => periodOf(serverId, part), environment);
        watches.set(serverId, { openedAt: at, own });
        own.start();
      }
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

  /** Окно скрыли или показали. */
  const onVisibility = (): void => { for (const { own } of watches.values()) own.visibilityChanged(); };
  document.addEventListener("visibilitychange", onVisibility);
  onBeforeUnmount(() => {
    document.removeEventListener("visibilitychange", onVisibility);
    for (const serverId of [...watches.keys()]) forget(serverId);
  });

  return { checkAll: () => { for (const { own } of watches.values()) own.check(parts); } };
}
