/**
 * Обход серверов по просьбе пользователя: подготовка, ход и итог. Живёт в
 * хранилище, а не в списке серверов: обход идёт, пока пользователь работает в
 * другом разделе. Порядок визитов решает `sweep.ts`.
 */
import { defineStore } from "pinia";
import { computed, ref, shallowRef } from "vue";
import { i18n } from "@/shared/i18n";
import { cancelRead, runLocal, runOperation } from "@/shared/api/operations";
import type { VisitOutcome, VisitPlan } from "@/shared/api/models";
import { failureParagraphs } from "@/shared/lib/connection-failure";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { confirmAction } from "@/shared/ui/confirm";
import { useInventory } from "./store";
import { startSweep, type Sweep, type SweepResult } from "./sweep";

/** Ячейка визита: по ней его отменяют. */
const slotOf = (serverId: string): string => `visit:${serverId}`;

export const useSweep = defineStore("inventory-sweep", () => {
  const inventory = useInventory();
  /** `preparing` — идут вопросы до начала; `done` — итог ждёт, пока его закроют. */
  const phase = ref<"idle" | "preparing" | "running" | "done">("idle");
  const total = ref(0);
  const stopping = ref(false);
  const results = shallowRef<ReadonlyMap<string, SweepResult>>(new Map());
  /** Серверы, которые читаются сейчас. */
  const current = shallowRef<readonly string[]>([]);
  /** Почему обход не начался. */
  const problem = shallowRef<readonly string[]>([]);
  const busy = computed(() => phase.value === "preparing" || phase.value === "running");
  let sweep: Sweep | null = null;

  /** Посещает сервер и сразу показывает прочитанное. */
  async function visit({ serverId, open }: VisitPlan): Promise<VisitOutcome> {
    const outcome = await runOperation<VisitOutcome>("visit_server", { serverId, open }, { slot: slotOf(serverId), background: true });
    if (outcome.outcome === "read") inventory.put(serverId, outcome.records);
    return outcome;
  }

  /** Говорит, сколько серверов войдут через агента: он может просить подтвердить каждую подпись. */
  function agentAgreed(count: number): Promise<boolean> {
    const { t } = i18n.global;
    return confirmAction({
      title: t("inventory.sweep.agent.title"),
      text: [t("inventory.sweep.agent.count", { count }, count), t("inventory.sweep.agent.text")],
      confirmLabel: t("inventory.sweep.agent.start"),
      cancelLabel: t("inventory.sweep.agent.cancel"),
    });
  }

  /** Всё, что нужно спросить до начала; `null` — пользователь отказался. */
  async function prepare(): Promise<VisitPlan[] | null> {
    const agents = (await runLocal<VisitPlan[]>("plan_visits", { secrets: false })).filter(({ agent, rejectedBy }) => agent && rejectedBy === null).length;
    if (agents && !(await agentAgreed(agents))) return null;
    return runLocal<VisitPlan[]>("plan_visits", { secrets: true });
  }

  /** Обходит все серверы. Второй обход, пока идёт первый, не начинается. */
  async function start(): Promise<void> {
    if (busy.value) return;
    phase.value = "preparing";
    problem.value = [];
    results.value = new Map();
    let plans: VisitPlan[] | null = null;
    try {
      plans = await prepare();
    } catch (error) {
      if (!(error instanceof OperationCancelledError)) problem.value = failureParagraphs(error);
    }
    if (!plans?.length) {
      phase.value = "idle";
      return;
    }
    total.value = plans.length;
    stopping.value = false;
    phase.value = "running";
    sweep = startSweep(plans, {
      visit,
      cancel: (serverId) => { cancelRead(slotOf(serverId)); },
      started: (serverId) => { current.value = [...current.value, serverId]; },
      settled: (serverId, result) => {
        current.value = current.value.filter((id) => id !== serverId);
        results.value = new Map(results.value).set(serverId, result);
      },
    });
    await sweep.finished;
    sweep = null;
    // Прерванный визит мог успеть записать часть описи, а неудачи знает база.
    await inventory.load();
    phase.value = "done";
  }

  /** Останавливает обход; прочитанное остаётся. */
  function stop(): void {
    stopping.value = true;
    sweep?.stop();
  }

  /** Убирает итог. */
  function dismiss(): void {
    if (phase.value === "done") phase.value = "idle";
    problem.value = [];
  }

  return { phase, busy, total, stopping, results, current, problem, start, stop, dismiss };
});
