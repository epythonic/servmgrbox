/**
 * Процессы без окна и сервера: нагрузка между двумя чтениями, поиск, порядок и
 * строки таблицы.
 */
import type { ProcessInfo, ProcessList } from "@/shared/api/models";

/** Через сколько экран перечитывает список сам. */
export const refreshPeriodMs = 5000;
/** Сколько строк таблицы показывается за раз. */
export const pageSize = 200;
/** С чтением старше этого нагрузка вышла бы средней за всё время, пока на экран не смотрели. */
export const staleAfterMs = 3 * refreshPeriodMs;
/** С чтением новее этого сравнивать рано: тик процессора — сотая доля секунды, и нагрузка вышла бы случайной. */
export const freshAfterMs = 1000;

/** По чему упорядочен список. */
export const sortings = ["cpu", "memory", "started", "name"] as const;
export type Sorting = (typeof sortings)[number];

/** Процесс вместе с нагрузкой, которую показывает экран. */
export interface ProcessRow extends ProcessInfo {
  key: string;
  /** Процентов одного ядра; `null`, если сравнить ещё не с чем. */
  cpu: number | null;
}

/** Процесс узнаётся по номеру и времени запуска: номер по очереди достаётся разным. */
export function keyOf({ pid, startedTicks }: Pick<ProcessInfo, "pid" | "startedTicks">): string {
  return `${String(pid)}:${String(startedTicks)}`;
}

/** Процент одного ядра по числу тиков за это время; `null`, если времени не прошло. */
function percentOf(ticks: number, seconds: number, ticksPerSecond: number): number | null {
  return seconds > 0 && ticks >= 0 ? (ticks * 100) / (seconds * ticksPerSecond) : null;
}

/**
 * Строки списка с нагрузкой. Сервер, прочитавший счётчики дважды, сравнивается
 * сам с собой, иначе берётся прежний список. Сервер мог перезагрузиться между
 * чтениями: его часы тогда идут с начала, и сравнивать не с чем.
 */
export function rowsOf(list: ProcessList, previous: ProcessList | null): ProcessRow[] {
  const { uptimeSeconds, earlierUptimeSeconds, ticksPerSecond } = list;
  const before = new Map(previous?.processes.map((process) => [keyOf(process), process.cpuTicks]) ?? []);
  return list.processes.map((process) => {
    const key = keyOf(process);
    const earlier = earlierUptimeSeconds === null ? before.get(key) : process.earlierCpuTicks;
    const since = earlierUptimeSeconds ?? previous?.uptimeSeconds;
    const cpu = earlier === undefined || earlier === null || since === undefined ? null : percentOf(process.cpuTicks - earlier, uptimeSeconds - since, ticksPerSecond);
    return { ...process, key, cpu };
  });
}

/** Сколько секунд процесс работает. */
export function ageOf({ startedTicks }: Pick<ProcessInfo, "startedTicks">, { uptimeSeconds, ticksPerSecond }: ProcessList): number {
  return Math.max(0, uptimeSeconds - startedTicks / ticksPerSecond);
}

/** Пользователь процесса: имя или номер, если имени сервер не знает. */
export function userOf({ user, userId }: Pick<ProcessInfo, "user" | "userId">): string {
  return user ?? String(userId);
}

/** Подходит ли процесс под поиск: имя, команда, пользователь или номер. */
function matches(row: ProcessRow, needle: string): boolean {
  return row.name.toLowerCase().includes(needle)
    || (row.command?.toLowerCase().includes(needle) ?? false)
    || userOf(row).toLowerCase().includes(needle)
    || String(row.pid).startsWith(needle);
}

/** Число для порядка «от большего»; неизвестное стоит в конце. */
const known = (value: number | null): number => value ?? -1;

/** Сравнение двух процессов в этом порядке. */
const orders: Record<Sorting, (left: ProcessRow, right: ProcessRow) => number> = {
  cpu: (left, right) => known(right.cpu) - known(left.cpu) || known(right.memoryBytes) - known(left.memoryBytes),
  memory: (left, right) => known(right.memoryBytes) - known(left.memoryBytes),
  started: (left, right) => right.startedTicks - left.startedTicks,
  name: (left, right) => left.name.localeCompare(right.name),
};

/** Строки, которые проходят поиск, в выбранном порядке. Поиск видит и потоки ядра, только если они включены. */
export function visibleRows(rows: readonly ProcessRow[], query: string, kernel: boolean, sorting: Sorting): ProcessRow[] {
  const needle = query.trim().toLowerCase();
  return rows
    .filter((row) => (kernel || !row.kernel) && (needle === "" || matches(row, needle)))
    .sort((left, right) => orders[sorting](left, right) || left.pid - right.pid);
}

/** Почему процесс нельзя завершить; `null` — можно. */
export function untouchable({ pid, kernel, state }: ProcessInfo): "init" | "kernel" | "zombie" | null {
  if (pid === 1) return "init";
  if (kernel) return "kernel";
  return state === "zombie" ? "zombie" : null;
}
