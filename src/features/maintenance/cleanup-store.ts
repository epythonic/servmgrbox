/**
 * Готовые очистки по серверам: размеры, идущая очистка и чем закончилась
 * каждая. Размеры читаются только по просьбе: на большом сервере Docker считает
 * их минутами.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { CleanupJob, CleanupOutcome, CleanupSizes } from "@/shared/api/models";
import { runOperation } from "@/shared/api/operations";
import { isConnected, sessionOf } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import { OperationCancelledError, type Judgement } from "@/shared/lib/operation-queue";

/** Вид очистки. */
export type CleanupKind = CleanupJob["kind"];

/** Чем закончилась очистка: ответ сервера или ошибка как есть. */
export type CleanupResult = { outcome: CleanupOutcome } | { error: unknown };

/** Очистки одного сервера. Объект каждый раз новый. */
export interface CleanupView {
  sizes: CleanupSizes | null;
  readAt: number | null;
  reading: boolean;
  error: unknown;
  /** Какая очистка идёт. */
  running: CleanupKind | null;
  results: ReadonlyMap<CleanupKind, CleanupResult>;
}

const empty: CleanupView = { sizes: null, readAt: null, reading: false, error: null, running: null, results: new Map() };

/** Чем назвать итог в списке операций, если это не обычный успех. */
function judge(answer: CleanupOutcome): Judgement | null {
  const { t } = i18n.global;
  if (answer.outcome === "unknown") return { outcome: "interrupted", message: t("maintenance.cleanup.outcome.unknown") };
  if (answer.outcome === "containers" && answer.problem) return { outcome: "failed", message: t("maintenance.cleanup.outcome.problem", { detail: answer.problem }) };
  return null;
}

/** Размеры после очистки: что измерено заново, то и показано. */
function afterCleanup(sizes: CleanupSizes, kind: CleanupKind, outcome: CleanupOutcome): CleanupSizes {
  if (outcome.outcome !== "measured") return sizes;
  return { ...sizes, [kind === "journal" ? "journalBytes" : "packagesBytes"]: outcome.afterBytes };
}

export const useCleanup = defineStore("cleanup", () => {
  const views = shallowRef<ReadonlyMap<string, CleanupView>>(new Map());

  /** Очистки сервера. */
  function viewOf(serverId: string): CleanupView {
    return views.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. После закрытия сеанса писать некуда. */
  function patch(serverId: string, change: Partial<CleanupView>): void {
    if (isConnected(serverId)) views.value = new Map(views.value).set(serverId, { ...viewOf(serverId), ...change });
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

  /** Читает размеры. Ошибка записывается рядом с прежним ответом. */
  async function read(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current || viewOf(serverId).reading) return;
    patch(serverId, { reading: true, error: null });
    try {
      const sizes = await runOperation<CleanupSizes>("get_cleanup_sizes", { serverId });
      if (current()) patch(serverId, { sizes, readAt: Date.now() });
    } catch (error) {
      if (current() && !(error instanceof OperationCancelledError)) patch(serverId, { error });
    } finally {
      if (current()) patch(serverId, { reading: false });
    }
  }

  /** Записывает, чем закончилась очистка; `null` стирает прежний итог. */
  function setResult(serverId: string, kind: CleanupKind, result: CleanupResult | null): void {
    const results = new Map(viewOf(serverId).results);
    if (result) results.set(kind, result);
    else results.delete(kind);
    patch(serverId, { results });
  }

  /** Выполняет очистку один раз. Согласие пользователя спрашивает экран. */
  async function clean(serverId: string, job: CleanupJob): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current || viewOf(serverId).running) return;
    patch(serverId, { running: job.kind });
    setResult(serverId, job.kind, null);
    let outcome: CleanupOutcome | null = null;
    try {
      outcome = await runOperation<CleanupOutcome>("run_cleanup", { serverId, job }, { judge });
      if (!current()) return;
      const { sizes } = viewOf(serverId);
      setResult(serverId, job.kind, { outcome });
      if (sizes) patch(serverId, { sizes: afterCleanup(sizes, job.kind, outcome) });
    } catch (error) {
      if (current() && !(error instanceof OperationCancelledError)) setResult(serverId, job.kind, { error });
    } finally {
      if (current()) patch(serverId, { running: null });
    }
    // Программа контейнеров новых размеров не называет, а после обрыва они неизвестны.
    if (current() && outcome && outcome.outcome !== "measured") await read(serverId);
  }

  // Сеанс закрыт: всё о сервере стирается.
  watch(
    () => [...views.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(views.value);
      for (const serverId of closed) next.delete(serverId);
      views.value = next;
    },
    { flush: "sync" },
  );

  return { viewOf, read, clean };
});
