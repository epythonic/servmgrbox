/**
 * Правила центра проблем: что из прочитанного считать проблемой, когда она
 * началась и когда закончилась. Чистые функции от прошлого состояния и новых
 * фактов: ни сервера, ни разметки здесь нет.
 *
 * Чего прочитать не удалось, то ни хорошо, ни плохо: прежняя проблема остаётся, а
 * сама проверка названа непроведённой.
 */
import type { ContainerSignals, FileSystem, ProblemLevel, ProblemPart, RebootNeed, SystemSignals, TroubledContainer, UpdateSignals } from "@/shared/api/models";
import { fullPercent } from "@/shared/lib/file-systems";
import { areListsOld, isSourceSilent, verdictOf, type Verdict } from "@/shared/lib/security-updates";
import type { ScreenId, SectionTarget } from "@/shared/sections";

/** Что случилось. */
export type ProblemFact =
  /** Кончается место или число файлов, которые ещё можно создать. */
  | { kind: "disk"; mount: string; by: "space" | "inodes"; percent: number }
  | { kind: "memory"; availableBytes: number; availablePercent: number }
  | { kind: "load"; load: number; cores: number }
  | { kind: "service"; name: string }
  | { kind: "container"; name: string; trouble: TroubledContainer["trouble"] }
  | { kind: "reboot"; need: RebootNeed }
  | { kind: "fixes"; count: number };

/** Проблема сервера. */
export interface Problem {
  /** По нему проблему узнают в следующем чтении и среди скрытых: `disk:/var`. */
  key: string;
  level: ProblemLevel;
  fact: ProblemFact;
  /** Когда она последний раз видна на сервере, `Date.now()`. */
  seenAt: number;
}

/** Проверка, которую провести не удалось, и почему. */
export type Unchecked =
  /** Сервер этого не сообщил. */
  | { check: "disks" | "memory" | "load" }
  /** Сетевая файловая система не ответила в срок. */
  | { check: "silentDisk"; mount: string }
  | { check: "services"; detail: string }
  | { check: "containers"; reason: "needsRoot" | "failed" | "incomplete"; detail: string }
  | { check: "fixes"; reason: Exclude<Verdict, "waiting" | "none" | "noManager"> | "oldLists" | "silentSource"; manager: string }
  | { check: "reboot"; need: RebootNeed };

/** Доступная память в одном из последних чтений. */
export interface MemoryReading { at: number; usedPercent: number }

/** Что правила помнят о части признаков и что о ней известно. */
export interface PartVerdict {
  problems: readonly Problem[];
  unchecked: readonly Unchecked[];
  /** Последние чтения памяти; есть только у части `system`. */
  memory: readonly MemoryReading[];
  /** Памяти, похоже, не хватает, но это ещё не подтверждено: читать надо чаще. */
  suspicious: boolean;
}

export const nothingKnown: PartVerdict = { problems: [], unchecked: [], memory: [], suspicious: false };

/** Порядок уровней: больше — тяжелее. */
const weights = { notice: 0, attention: 1, critical: 2 } as const satisfies Record<ProblemLevel, number>;

/** Насколько первый уровень тяжелее второго; ноль — одинаковы. */
export function compareLevels(one: ProblemLevel, other: ProblemLevel): number {
  return weights[one] - weights[other];
}

/** Самый тяжёлый из уровней; `null`, если их нет. */
export function worstOf(levels: readonly ProblemLevel[]): ProblemLevel | null {
  return levels.reduce<ProblemLevel | null>((worst, level) => (worst === null || compareLevels(level, worst) > 0 ? level : worst), null);
}

/** Пороги величины, которая тем хуже, чем больше. */
interface Limits {
  attention: number;
  critical: number;
  /** Насколько надо отойти от порога, чтобы проблема закончилась: иначе она мигала бы. */
  margin: number;
}

const diskLimits: Limits = { attention: fullPercent, critical: 95, margin: 5 };
/** Занятая память: 90 % — это меньше 10 % доступной. */
const memoryLimits: Limits = { attention: 90, critical: 95, margin: 5 };
/** Средняя нагрузка на одно ядро. Критической она не бывает: сервер занят, но работает. */
const loadLimits: Limits = { attention: 2, critical: Infinity, margin: 0.5 };

/** Сколько чтений памяти подряд подтверждают, что её не хватает. */
const memoryReadings = 3;
/** Чтения старше этого не «подряд»: окно было скрыто или сервер не отвечал. */
const memoryWindowMs = 200_000;

/** Уровень величины с учётом того, каким он был. */
function grade(value: number, limits: Limits, before: ProblemLevel | null): "attention" | "critical" | null {
  if (value > limits.critical || (before === "critical" && value > limits.critical - limits.margin)) return "critical";
  if (value > limits.attention || (before !== null && value > limits.attention - limits.margin)) return "attention";
  return null;
}

/** Прежняя проблема с этим ключом. */
function known(before: readonly Problem[], key: string): Problem | null {
  return before.find((problem) => problem.key === key) ?? null;
}

/** Проблема диска; у одной файловой системы она одна, даже если кончается и место, и inode. */
function diskProblem({ mount, space, inodes }: FileSystem, before: readonly Problem[], at: number): Problem[] {
  const key = `disk:${mount}`;
  const previous = known(before, key);
  const measures = [
    ...(space ? [{ by: "space" as const, percent: space.percent }] : []),
    ...(inodes ? [{ by: "inodes" as const, percent: inodes.percent }] : []),
  ].flatMap(({ by, percent }) => {
    const same = previous?.fact.kind === "disk" && previous.fact.by === by;
    const level = grade(percent, diskLimits, same ? previous.level : null);
    return level ? [{ level, fact: { kind: "disk" as const, mount, by, percent } }] : [];
  });
  const [worst] = measures.sort((one, other) => compareLevels(other.level, one.level) || other.fact.percent - one.fact.percent);
  return worst ? [{ key, ...worst, seenAt: at }] : [];
}

/** Проблема памяти: только если её мало в нескольких чтениях подряд. */
function memoryVerdict(signals: SystemSignals, before: PartVerdict, at: number): Pick<PartVerdict, "problems" | "memory" | "suspicious"> {
  const previous = known(before.problems, "memory");
  if (!signals.memory) return { problems: previous ? [previous] : [], memory: [], suspicious: false };
  const { percent, freeBytes } = signals.memory;
  const memory = [...before.memory.filter((reading) => at - reading.at <= memoryWindowMs), { at, usedPercent: percent }].slice(-memoryReadings);
  const lowest = Math.min(...memory.map((reading) => reading.usedPercent));
  const confirmed = memory.length === memoryReadings ? grade(lowest, memoryLimits, null) : null;
  // Уже известная проблема держится сама, но тяжелее становится только с подтверждением.
  const now = previous ? grade(percent, memoryLimits, previous.level) : null;
  const kept = now && previous && compareLevels(now, previous.level) > 0 ? previous.level : now;
  const level = worstOf([confirmed, kept].filter((item) => item !== null));
  const seems = grade(percent, memoryLimits, null);
  return {
    problems: level ? [{ key: "memory", level, fact: { kind: "memory", availableBytes: freeBytes, availablePercent: 100 - percent }, seenAt: at }] : [],
    memory,
    suspicious: seems !== null && (level === null || compareLevels(seems, level) > 0),
  };
}

/** Разбирает частые признаки. */
export function judgeSystem(signals: SystemSignals, before: PartVerdict, at: number): PartVerdict {
  const { load, cores, disks, services } = signals;
  const silent = disks.filter((disk) => disk.silent);
  const memory = memoryVerdict(signals, before, at);
  const loadBefore = known(before.problems, "load");
  const loadLevel = load !== null && cores !== null ? grade(load / cores, loadLimits, loadBefore?.level ?? null) : null;
  return {
    problems: [
      ...disks.flatMap((disk) => (disk.silent ? [] : diskProblem(disk, before.problems, at))),
      ...before.problems.filter(({ key, fact }) => fact.kind === "disk" && (!disks.length || silent.some((disk) => key === `disk:${disk.mount}`))),
      ...memory.problems,
      ...(load === null || cores === null ? (loadBefore ? [loadBefore] : []) : loadLevel ? [{ key: "load", level: loadLevel, fact: { kind: "load" as const, load, cores }, seenAt: at }] : []),
      ...(services.status === "known"
        ? [...new Set(services.names)].map((name): Problem => ({ key: `service:${name}`, level: "critical", fact: { kind: "service", name }, seenAt: at }))
        : services.status === "unread" ? before.problems.filter(({ fact }) => fact.kind === "service") : []),
    ],
    unchecked: [
      ...(disks.length ? [] : [{ check: "disks" as const }]),
      ...silent.map(({ mount }) => ({ check: "silentDisk" as const, mount })),
      ...(signals.memory ? [] : [{ check: "memory" as const }]),
      ...(load === null || cores === null ? [{ check: "load" as const }] : []),
      ...(services.status === "unread" ? [{ check: "services" as const, detail: services.detail }] : []),
    ],
    memory: memory.memory,
    suspicious: memory.suspicious,
  };
}

/** Разбирает признаки контейнеров. */
export function judgeContainers(signals: ContainerSignals, before: PartVerdict, at: number): PartVerdict {
  if (signals.status === "absent") return nothingKnown;
  if (signals.status !== "known") {
    return { ...nothingKnown, problems: before.problems, unchecked: [{ check: "containers", reason: signals.status, detail: signals.status === "failed" ? signals.detail : "" }] };
  }
  const found = signals.troubled.map(({ name, trouble }): Problem => ({ key: `container:${name}`, level: "attention", fact: { kind: "container", name, trouble }, seenAt: at }));
  // Список прочитан не весь: о тех, кого в нём нет, ничего не известно.
  const missed = signals.complete ? [] : before.problems.filter(({ key }) => !found.some((problem) => problem.key === key));
  return { ...nothingKnown, problems: [...found, ...missed], unchecked: signals.complete ? [] : [{ check: "containers", reason: "incomplete", detail: "" }] };
}

/** Разбирает редкие признаки: теми же ответами, что в своих разделах. */
export function judgeUpdates(signals: UpdateSignals, before: PartVerdict, at: number): PartVerdict {
  const { reboot, managerName: manager } = signals;
  const verdict = verdictOf(signals);
  const count = signals.updates?.fixes.length ?? 0;
  const answered = verdict === "waiting" || verdict === "none";
  const fixesBefore = known(before.problems, "fixes");
  const doubts: Unchecked[] = answered
    ? [
        ...(areListsOld(signals) ? [{ check: "fixes" as const, reason: "oldLists" as const, manager }] : []),
        ...(isSourceSilent(signals) ? [{ check: "fixes" as const, reason: "silentSource" as const, manager }] : []),
      ]
    : verdict === "noManager" ? [] : [{ check: "fixes", reason: verdict, manager }];
  return {
    ...nothingKnown,
    problems: [
      ...(count ? [{ key: "fixes", level: "notice" as const, fact: { kind: "fixes" as const, count }, seenAt: at }] : fixesBefore && !answered && verdict !== "noManager" ? [fixesBefore] : []),
      // Пропавшая отметка значит, что сервер уже перезагрузили: прежний ответ не держится.
      ...(reboot.state === "needed" ? [{ key: "reboot", level: "notice" as const, fact: { kind: "reboot" as const, need: reboot }, seenAt: at }] : []),
    ],
    unchecked: [...doubts, ...(reboot.state === "unknown" ? [{ check: "reboot" as const, need: reboot }] : [])],
  };
}

/** К какой части относится проблема с этим ключом. */
export function partOf(key: string): ProblemPart {
  if (key.startsWith("container:")) return "containers";
  return key === "fixes" || key === "reboot" ? "updates" : "system";
}

/**
 * Закончилась ли проблема с этим ключом: удачная проверка её не нашла. Нужно
 * скрытым: после перезапуска приложения прежнего состояния нет, а «не
 * проверено» и «памяти снова мало, но это ещё не подтверждено» — не конец.
 */
export function hasEnded(key: string, { problems, unchecked, suspicious }: PartVerdict): boolean {
  if (known(problems, key)) return false;
  if (key === "memory") return !suspicious && !unchecked.some(({ check }) => check === "memory");
  if (key === "load") return !unchecked.some(({ check }) => check === "load");
  if (key === "fixes") return !unchecked.some((item) => item.check === "fixes" && item.reason !== "oldLists" && item.reason !== "silentSource");
  if (key === "reboot") return true;
  if (key.startsWith("disk:")) return !unchecked.some((item) => item.check === "disks" || (item.check === "silentDisk" && key === `disk:${item.mount}`));
  return !unchecked.some(({ check }) => check === (key.startsWith("container:") ? "containers" : "services"));
}

/** Порядок в списке: тяжёлые впереди, внутри уровня — по виду. */
const kindOrder = ["service", "disk", "memory", "load", "container", "reboot", "fixes"] as const satisfies readonly ProblemFact["kind"][];

/** Проблемы в том порядке, в котором их показывают. */
export function ordered(problems: readonly Problem[]): Problem[] {
  return [...problems].sort((one, other) => compareLevels(other.level, one.level) || kindOrder.indexOf(one.fact.kind) - kindOrder.indexOf(other.fact.kind) || one.key.localeCompare(other.key));
}

/** Раздел, где проблему решают, и что в нём открыть. */
export function placeOf({ fact }: Problem): { section: ScreenId; inside?: SectionTarget } {
  switch (fact.kind) {
    case "disk": return { section: "disk" };
    case "memory":
    case "load": return { section: "processes" };
    case "service": return { section: "services", inside: { kind: "services", query: fact.name } };
    case "container": return { section: "containers", inside: { kind: "containers", query: fact.name } };
    case "reboot": return { section: "maintenance" };
    case "fixes": return { section: "security" };
  }
}
