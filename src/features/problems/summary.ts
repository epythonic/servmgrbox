/**
 * Сводка сервера для списка серверов: что показать из прочитанного, насколько
 * это свежо и какая величина связана с проблемой. Чистые функции: ни сервера, ни
 * базы, ни разметки здесь нет.
 */
import type { FileSystem, ProblemLevel, ServerProfile, ServerSummary, SummaryAddress, SummaryDisk, SystemSignals } from "@/shared/api/models";
import { worstOf, type Problem } from "./rules";

/** Как часто читаются величины сводки. */
export const systemPeriodMs = 60_000;
/** Прочитанное раньше уже не «сейчас»: одно чтение пропущено. */
const freshForMs = 2 * systemPeriodMs;

/** Величины, рядом с которыми бывает отметка о проблеме. */
export type SummaryMarks = Readonly<Record<"memory" | "disk" | "load", ProblemLevel | null>>;

/** Последние частые признаки сервера и время, когда они получены. */
export interface SystemFacts {
  signals: SystemSignals;
  at: number;
}

/** Куда подключаются к серверу: за другим адресом может быть другая машина. */
export function addressFor(server: ServerProfile | null): SummaryAddress | null {
  return server && { host: server.host, port: server.port, jumpHostId: server.jumpHostId ?? null };
}

/** Диск с наибольшей долей занятого места; при равенстве — системный. Молчащие и без размера не участвуют. */
export function fullestDisk(disks: readonly FileSystem[]): SummaryDisk | null {
  return disks.reduce<SummaryDisk | null>((fullest, { mount, silent, space }) => {
    if (silent || !space) return fullest;
    const fuller = fullest === null || space.percent > fullest.percent || (space.percent === fullest.percent && mount === "/");
    return fuller ? { mount, percent: space.percent } : fullest;
  }, null);
}

/** Составляет сводку. `pressing` — проблемы, которые входят в число на кнопке. */
export function summarize({ signals, at }: SystemFacts, pressing: readonly Problem[]): ServerSummary {
  return {
    readAt: at,
    memoryPercent: signals.memory?.percent ?? null,
    disk: fullestDisk(signals.disks),
    load: signals.load,
    cores: signals.cores,
    problems: pressing.length,
    level: worstOf(pressing.map(({ level }) => level)),
  };
}

/** Можно ли показать величины без их времени: последнее чтение удалось, и следующее ещё не просрочено. */
export function isFresh(readAt: number, failed: boolean, now: number): boolean {
  return !failed && now - readAt <= freshForMs;
}

/** Уровни проблем, связанных с величинами сводки: теми же правилами, что в центре проблем. */
export function marksOf(pressing: readonly Problem[], disk: SummaryDisk | null): SummaryMarks {
  /** Уровень проблемы с этим ключом. */
  const levelOf = (key: string): ProblemLevel | null => pressing.find((problem) => problem.key === key)?.level ?? null;
  return { memory: levelOf("memory"), load: levelOf("load"), disk: disk && levelOf(`disk:${disk.mount}`) };
}

/** Путь диска не длиннее `limit` знаков: середина заменена многоточием, потому что различают папки обычно по концу. */
export function shortMount(mount: string, limit = 28): string {
  const signs = [...mount];
  if (signs.length <= limit) return mount;
  const head = Math.floor((limit - 1) / 3);
  return `${signs.slice(0, head).join("")}…${signs.slice(head + 1 - limit).join("")}`;
}
