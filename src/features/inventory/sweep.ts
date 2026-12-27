/**
 * Порядок обхода серверов: кого посещать вместе, кого по одному, а к кому не ходить
 * вовсе. О Tauri и окнах не знает: визит и его отмену получает снаружи.
 *
 * Правила берегут доступ. Серверы за одним промежуточным идут друг за другом:
 * каждый визит входит и на него. Вход через агента — тоже по одному: пользователь
 * видит один запрос за раз.
 */
import type { ConnectionStep, InventoryRecord, VisitFailure, VisitOutcome, VisitPlan } from "@/shared/api/models";
import { errorText } from "@/shared/lib/error-text";
import { OperationCancelledError } from "@/shared/lib/operation-queue";

/** Сколько серверов посещать сразу. */
export const sweepWidth = 4;
/**
 * Сколько ждать один сервер. Бэкенд укладывается в этот срок сам; здесь — на
 * случай, если он не ответил.
 */
export const visitLimitMs = 60_000;

/** Почему опись сервера не обновлена. `by` — сервер, из-за которого: он сам или промежуточный. */
export type Miss =
  | { code: "hostKeyUnknown" | "hostKeyChanged" | "rejectedBefore"; by: string }
  | { code: "vaultLocked" | "agentStopped" | "stopped" | "tooLong" | "disconnected" }
  /** Прочитанное отброшено: за время визита у сервера сменили адрес. */
  | { code: "changed" }
  /** Не подключились. `untried` — и не пробовали: промежуточный уже подвёл другого. */
  | { code: "failed"; failure: VisitFailure; untried: boolean }
  /** Подключились, но не прочитали ничего. */
  | { code: "unread"; detail: string }
  | { code: "broken"; detail: string };

/** Чем кончился визит к одному серверу. */
export type SweepResult =
  | { kind: "updated" }
  /** Прочитано не всё; здесь части, которым чего-то не хватает. */
  | { kind: "partial"; records: readonly InventoryRecord[] }
  | { kind: "missed"; miss: Miss };

/** Отказы, после которых агента больше не спрашивают. */
const agentRefusals: ReadonlySet<ConnectionStep> = new Set<ConnectionStep>(["agentRefused", "agentSilent"]);

/** Причина неудачного визита; `null` — визит удался. */
export function missOf(outcome: VisitOutcome): Miss | null {
  switch (outcome.outcome) {
    case "read": return null;
    case "hostKey": return { code: outcome.changed ? "hostKeyChanged" : "hostKeyUnknown", by: outcome.serverId };
    case "vaultLocked": return { code: "vaultLocked" };
    case "disconnected": return { code: "disconnected" };
    case "rejectedBefore": return { code: "rejectedBefore", by: outcome.serverId };
    case "failed": return { code: "failed", failure: outcome.failure, untried: false };
    case "broken": return { code: "broken", detail: outcome.detail };
  }
}

/** Итог визита: обновлено всё, часть или ничего. */
function resultOf(outcome: VisitOutcome): SweepResult {
  const miss = missOf(outcome);
  if (miss) return { kind: "missed", miss };
  const records = outcome.outcome === "read" ? outcome.records : [];
  if (!records.length) return { kind: "missed", miss: { code: "changed" } };
  if (records.every(({ failure }) => failure?.gap === "failed")) return { kind: "missed", miss: { code: "unread", detail: records[0]?.failure?.detail ?? "" } };
  const lacking = records.filter(({ complete, failure }) => failure !== null || !complete);
  return lacking.length ? { kind: "partial", records: lacking } : { kind: "updated" };
}

/** Кто не пустил дальше: через этот сервер ходить больше незачем. */
function culprit(miss: Miss): string | null {
  if (miss.code === "failed") return miss.failure.serverId;
  return "by" in miss ? miss.by : null;
}

/** Что обходу нужно от внешнего мира. */
export interface SweepDependencies {
  /** Посещает сервер плана. Отменённый визит отклоняется `OperationCancelledError`. */
  visit: (plan: VisitPlan) => Promise<VisitOutcome>;
  /** Прекращает визит. */
  cancel: (serverId: string) => void;
  /** Визит начался. */
  started?: (serverId: string) => void;
  /** Стало известно, чем кончилось с сервером; у пропущенных визита не было. */
  settled: (serverId: string, result: SweepResult) => void;
}

/** Идущий обход. */
export interface Sweep {
  /** Не начинает новых визитов и прекращает идущие. */
  stop: () => void;
  /** Исполняется, когда известно обо всех серверах; не отклоняется. */
  finished: Promise<void>;
}

/** Обходит серверы плана в его порядке. */
export function startSweep(plans: readonly VisitPlan[], { visit, cancel, started, settled }: SweepDependencies): Sweep {
  let waiting = [...plans];
  const running = new Set<string>();
  /** Чем заняты идущие визиты: серверы, на которые они входят, и агент. */
  const busy = new Set<string>();
  /** Серверы, через которые не пройти, и почему. */
  const closed = new Map<string, Miss>();
  let agentStopped = false;
  let stopped = false;
  let finish = (): void => undefined;
  const finished = new Promise<void>((resolve) => { finish = resolve; });

  /** Что занимает визит. К открытому серверу не входят, и он не мешает никому. */
  const needs = ({ serverId, way, open, agent }: VisitPlan): string[] => (open ? [serverId] : [...way, ...(agent ? ["agent:"] : [])]);

  /** Почему визит не нужен; `null` — нужен. */
  function refusal({ serverId, way, open, agent, rejectedBy }: VisitPlan): Miss | null {
    if (stopped) return { code: "stopped" };
    if (open) return null;
    if (rejectedBy !== null) return { code: "rejectedBefore", by: rejectedBy };
    // Он уже подвёл того, кто за ним: вторая попытка сказала бы то же самое.
    const own = closed.get(serverId);
    if (own) return own.code === "failed" ? { ...own, failure: { ...own.failure, target: null } } : own;
    const reason = way.filter((id) => id !== serverId).map((id) => closed.get(id)).find((miss) => miss !== undefined);
    if (reason) return reason.code === "failed" ? { ...reason, untried: true } : reason;
    return agent && agentStopped ? { code: "agentStopped" } : null;
  }

  /** Посещает сервер и ждёт не дольше срока. */
  async function attempt(plan: VisitPlan): Promise<SweepResult> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<SweepResult>((resolve) => {
      timer = setTimeout(() => {
        resolve({ kind: "missed", miss: { code: "tooLong" } });
        cancel(plan.serverId);
      }, visitLimitMs);
    });
    try {
      return await Promise.race([visit(plan).then(resultOf), late]);
    } catch (error) {
      return { kind: "missed", miss: error instanceof OperationCancelledError ? { code: "stopped" } : { code: "broken", detail: errorText(error) } };
    } finally {
      clearTimeout(timer);
    }
  }

  /** Проводит визит и освобождает то, что он занимал. */
  async function run(plan: VisitPlan): Promise<void> {
    const taken = needs(plan);
    running.add(plan.serverId);
    for (const need of taken) busy.add(need);
    started?.(plan.serverId);
    const result = await attempt(plan);
    if (result.kind === "missed") {
      const { miss } = result;
      const by = culprit(miss);
      if (by) closed.set(by, miss);
      if (miss.code === "failed" && agentRefusals.has(miss.failure.step)) agentStopped = true;
    }
    running.delete(plan.serverId);
    for (const need of taken) busy.delete(need);
    settled(plan.serverId, result);
    advance();
  }

  /** Начинает всё, что можно начать сейчас. */
  function advance(): void {
    const left: VisitPlan[] = [];
    for (const plan of waiting) {
      const miss = refusal(plan);
      if (miss) settled(plan.serverId, { kind: "missed", miss });
      else if (running.size < sweepWidth && !needs(plan).some((need) => busy.has(need))) void run(plan);
      else left.push(plan);
    }
    waiting = left;
    if (!waiting.length && !running.size) finish();
  }

  advance();
  return {
    stop() {
      if (stopped) return;
      stopped = true;
      for (const serverId of running) cancel(serverId);
      advance();
    },
    finished,
  };
}
