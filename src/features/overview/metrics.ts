/**
 * Расчёты обзора: загрузка процессора между чтениями, история для графиков,
 * выбор дисков, нагрузка относительно ядер. Чистые функции без Vue и бэкенда.
 * Чего сервер не сообщил, остаётся `null`: нулём неизвестное не заменяется.
 */
import type { CpuOverview, CpuTicks, FileSystem, ServerOverview } from "@/shared/api/models";

/** Как часто обзор перечитывается, пока он на экране. */
export const refreshPeriodMs = 5000;
/** Сколько точек хранит история: десять минут при обычном периоде. */
export const historyLimit = 120;
/**
 * На сколько точек рассчитана ширина графика, пока история короче: две
 * минуты. Иначе первые точки заняли бы несколько пикселей у правого края.
 */
const narrowestChart = 24;

/** На сколько точек рассчитать ширину графика для ряда такой длины. */
export function chartSlots(length: number): number {
  return Math.min(historyLimit, Math.max(narrowestChart, length));
}
/**
 * Между соседними точками прошло больше стольких периодов — значит, чтений в
 * это время не было, и график в этом месте не соединяется.
 */
const gapPeriods = 2.5;

/** Одно чтение в истории. Значение `null` — сервер его не сообщил или чтение не удалось. */
export interface Sample {
  /** Когда приложение получило ответ, `Date.now()`. */
  at: number;
  /** Загрузка процессора, проценты. */
  cpu: number | null;
  /** Занятая память, проценты. */
  memory: number | null;
  /** Средняя нагрузка за минуту. */
  load: number | null;
}

/** Величина, для которой строится график. */
export type Metric = "cpu" | "memory" | "load";

/** Счётчики процессора прошлого чтения и время, когда оно пришло. */
export interface Reading {
  ticks: CpuTicks | null;
  at: number;
}

/**
 * Загрузка процессора в процентах. Считается по разнице счётчиков с прошлым
 * чтением: это загрузка за весь период, а не за миг. Если прошлого чтения
 * нет, оно было давно или счётчики пошли назад (сервер перезагрузился),
 * берётся короткий замер из самого ответа.
 */
export function cpuPercent(cpu: CpuOverview, previous: Reading | null, at: number): number | null {
  const { ticks } = cpu;
  const recent = previous !== null && at - previous.at <= gapPeriods * refreshPeriodMs;
  if (ticks && recent && previous.ticks && ticks.total > previous.ticks.total && ticks.busy >= previous.ticks.busy) {
    const share = (ticks.busy - previous.ticks.busy) / (ticks.total - previous.ticks.total);
    return Math.min(100, Math.max(0, share * 100));
  }
  return cpu.percent;
}

/** Точка истории из ответа сервера. */
export function sampleOf(overview: ServerOverview, previous: Reading | null, at: number): Sample {
  return { at, cpu: cpuPercent(overview.cpu, previous, at), memory: overview.memory?.percent ?? null, load: overview.loadAverages?.[0] ?? null };
}

/** Добавляет точку; старые сверх предела отбрасываются. */
export function appendSample(history: readonly Sample[], sample: Sample, limit = historyLimit): Sample[] {
  return [...history, sample].slice(-limit);
}

/**
 * Отмечает неудачное чтение: на графиках в этом месте будет разрыв. Несколько
 * неудач подряд дают одну отметку, чтобы они не вытеснили настоящие точки.
 */
export function appendGap(history: readonly Sample[], at: number, limit = historyLimit): Sample[] {
  const gap: Sample = { at, cpu: null, memory: null, load: null };
  const last = history.at(-1);
  if (!last) return [];
  const repeated = last.cpu === null && last.memory === null && last.load === null;
  return repeated ? [...history.slice(0, -1), gap] : appendSample(history, gap, limit);
}

/**
 * Ряд для графика. `null` стоит там, где значения нет и где между соседними
 * чтениями прошло слишком много времени: пользователь уходил с обзора или
 * окно было скрыто.
 */
export function seriesOf(history: readonly Sample[], metric: Metric): (number | null)[] {
  const series: (number | null)[] = [];
  history.forEach((sample, index) => {
    const before = history[index - 1];
    const apart = before !== undefined && sample.at - before.at > gapPeriods * refreshPeriodMs;
    // Один разрыв на одно место: второй подряд только занял бы место на графике.
    if (apart && sample[metric] !== null && series.at(-1) !== null) series.push(null);
    series.push(sample[metric]);
  });
  return series;
}

/** Диски для показа: системный и самые заполненные из остальных. */
export interface ShownDisks {
  /** Файловая система, смонтированная в `/`; `null`, если сервер её не назвал. */
  root: FileSystem | null;
  /** До пяти остальных: молчащие, за ними самые заполненные. */
  others: FileSystem[];
  /** Сколько файловых систем не показано. */
  hidden: number;
}

/** Место в списке: молчащая система важнее любой заполненной, а без размера — последняя. */
function weight({ silent, space }: FileSystem): number {
  return silent ? Infinity : (space?.percent ?? -1);
}

/** Выбирает, какие файловые системы показать. */
export function pickDisks(disks: readonly FileSystem[], limit = 5): ShownDisks {
  const root = disks.find((disk) => disk.mount === "/") ?? null;
  const rest = disks.filter((disk) => disk !== root).sort((left, right) => (weight(left) === weight(right) ? 0 : weight(right) - weight(left)));
  return { root, others: rest.slice(0, limit), hidden: Math.max(0, rest.length - limit) };
}

/**
 * Нагрузка относительно числа ядер: 2 при четырёх ядрах — это половина.
 * `null`, если число ядер неизвестно: сравнивать не с чем.
 */
export function loadShare(load: number, cores: number | null): number | null {
  return cores !== null && cores > 0 ? load / cores : null;
}
