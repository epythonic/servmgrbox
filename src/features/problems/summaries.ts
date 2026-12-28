/**
 * Сводки серверов: нынешняя у подключённых и последняя известная у остальных.
 * Величины и проблемы берутся из хранилища проблем, само это хранилище сервер не
 * читает. Что и когда записать в базу, решает каркас (`src/app/summary-watch.ts`).
 */
import { defineStore } from "pinia";
import { ref, shallowRef } from "vue";
import { getServerSummaries, saveServerSummary } from "@/shared/api/backend";
import type { ServerProfile, ServerSummary, SummaryAddress } from "@/shared/api/models";
import { createLatestSaver } from "@/shared/lib/latest-saver";
import { reportSaveFailure } from "@/shared/lib/save-failure";
import { useProblems } from "./store";
import { addressFor, isFresh, marksOf, summarize, type SummaryMarks } from "./summary";

/** Сводка, как её показывает строка сервера. */
export interface ShownSummary {
  summary: ServerSummary;
  /** Величины нынешние: время рядом с ними не нужно. */
  fresh: boolean;
  /** Подключён ли сервер, то есть относятся ли к нему `uptimeSeconds` и `marks`. */
  live: boolean;
  /** Время работы; у неподключённого сервера неизвестно: его могли перезагрузить. */
  uptimeSeconds: number | null;
  marks: SummaryMarks;
}

const noMarks: SummaryMarks = { memory: null, disk: null, load: null };

export const useSummaries = defineStore("summaries", () => {
  const problems = useProblems();
  /** Последнее известное: из базы и из этого запуска. */
  const past = shallowRef<ReadonlyMap<string, ServerSummary>>(new Map());
  /** Часы, по которым сводка перестаёт быть нынешней. */
  const now = ref(Date.now());
  /** Записи одного сервера идут друг за другом. */
  const savers = new Map<string, (value: { address: SummaryAddress; summary: ServerSummary }) => void>();

  /** Сводка из прочитанного в этом сеансе; `null`, если сервер не подключён или ещё не ответил. */
  function liveOf(serverId: string): ServerSummary | null {
    const facts = problems.factsOf(serverId);
    return facts && summarize(facts, problems.pressingOf(serverId));
  }

  /** Что показать в строке сервера; `null` — о нём ничего не известно. */
  function shownOf(serverId: string): ShownSummary | null {
    const live = liveOf(serverId);
    if (!live) {
      const summary = past.value.get(serverId);
      return summary ? { summary, fresh: false, live: false, uptimeSeconds: null, marks: noMarks } : null;
    }
    return {
      summary: live,
      fresh: isFresh(live.readAt, problems.stateOf(serverId)?.system.failure != null, now.value),
      live: true,
      uptimeSeconds: problems.factsOf(serverId)?.signals.uptimeSeconds ?? null,
      marks: marksOf(problems.pressingOf(serverId), live.disk),
    };
  }

  /**
   * Перечитывает сохранённое: при запуске и когда серверы изменились и часть
   * сводок стёрта. Ошибку не бросает: без прошлых сводок список работает.
   */
  async function load(): Promise<void> {
    try {
      const saved = await getServerSummaries();
      const kept = [...past.value].filter(([serverId]) => liveOf(serverId) !== null);
      past.value = new Map([...saved.map(({ serverId, summary }) => [serverId, summary] as const), ...kept]);
    } catch (error) {
      reportSaveFailure(error);
    }
  }

  /** Запоминает нынешнюю сводку сервера вместе с адресом, по которому он подключён. */
  function remember(server: ServerProfile): void {
    const { id } = server;
    const [summary, address] = [liveOf(id), addressFor(server)];
    if (!summary || !address) return;
    past.value = new Map(past.value).set(id, summary);
    const save = savers.get(id) ?? createLatestSaver((value: { address: SummaryAddress; summary: ServerSummary }) => saveServerSummary(id, value.address, value.summary), reportSaveFailure);
    savers.set(id, save);
    save({ address, summary });
  }

  /** Переводит часы. */
  function tick(): void {
    now.value = Date.now();
  }

  return { liveOf, shownOf, load, remember, tick };
});
