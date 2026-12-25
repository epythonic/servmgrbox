/**
 * Завершение процесса: вопрос, один сигнал и исход словами. Сервер и процесс
 * запоминаются в момент нажатия: как бы ни переставился список, сигнал
 * относится к ним.
 */
import type { SignalOutcome } from "@/shared/api/models";
import { runOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError, type Judgement } from "@/shared/lib/operation-queue";
import { describeProcessFailure } from "@/shared/lib/process-failure";
import { confirmAction, type ConfirmRequest } from "@/shared/ui/confirm";
import { userOf, type ProcessRow } from "./processes";
import { useProcesses, type Selection } from "./store";

/** Имя процесса с номером, как его называют вопрос и итог. */
function titleOf({ name, pid }: ProcessRow): string {
  return `${name} (${String(pid)})`;
}

/** Вопрос перед сигналом: кто это, что с ним будет и чем это опасно. */
export function questionFor({ row, details }: Pick<Selection, "row" | "details">, force: boolean): ConfirmRequest {
  const { t } = i18n.global;
  const unit = details?.unit;
  return {
    title: t(row.guardsAccess ? "processes.confirm.accessTitle" : force ? "processes.confirm.killTitle" : "processes.confirm.endTitle"),
    text: [
      t("processes.confirm.who", { process: titleOf(row), user: userOf(row) }),
      ...(row.guardsAccess ? [t("processes.confirm.accessText")] : []),
      t(force ? "processes.confirm.killText" : "processes.confirm.endText"),
      ...(unit ? [t(unit.user ? "processes.confirm.userUnit" : "processes.confirm.unit", { unit: unit.name })] : []),
    ],
    confirmLabel: t(force ? "processes.actions.kill" : "processes.actions.end"),
    cancelLabel: t("processes.confirm.cancel"),
    danger: row.guardsAccess,
  };
}

/** Исход словами: завершён ли процесс и что делать, если нет. */
export function outcomeNotice(row: ProcessRow, force: boolean, outcome: SignalOutcome): Notice {
  const { t } = i18n.global;
  const key = outcome === "running" && force ? "stuck" : outcome;
  return { text: [t(`processes.outcome.${key}`, { process: titleOf(row) })], failed: outcome === "running" };
}

/** Итог для списка операций; `null` — обычное «выполнено». */
function judge(row: ProcessRow, force: boolean, outcome: SignalOutcome): Judgement | null {
  return outcome === "running" ? { outcome: "failed", message: outcomeNotice(row, force, outcome).text.join(" ") } : null;
}

/** Абзацы об ошибке: причина по коду или, если связь прервалась, что исход неизвестен. */
export function failureLines(row: ProcessRow, error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeProcessFailure(error);
  if (!failure.coded) return [t("processes.outcome.unknown", { process: titleOf(row) }), ...(failure.detail ? [failure.detail] : [])];
  return [t(failure.key, { process: titleOf(row) }), ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : [])];
}

/**
 * Завершает процесс: спрашивает, отправляет сигнал один раз и показывает исход.
 * С `force` процесс останавливается силой. Отказ на вопрос ничего не отправляет.
 */
export async function endProcess(serverId: string, selection: Pick<Selection, "row" | "details">, force: boolean): Promise<void> {
  const store = useProcesses();
  const { row } = selection;
  if (store.stateOf(serverId).acting.has(row.key) || !(await confirmAction(questionFor(selection, force)))) return;
  if (store.stateOf(serverId).acting.has(row.key)) return;
  store.setActing(serverId, row.key, true);
  store.setNotice(serverId, null);
  try {
    const outcome = await runOperation<SignalOutcome>(
      "signal_process",
      { serverId, pid: row.pid, startedTicks: row.startedTicks, force, accessLossAccepted: row.guardsAccess },
      { subject: titleOf(row), judge: (answer) => judge(row, force, answer) },
    );
    store.setNotice(serverId, outcomeNotice(row, force, outcome));
  } catch (error) {
    // Сигнал, который ещё ждал очереди, не отправлен, и говорить не о чем.
    if (!(error instanceof OperationCancelledError) || error.outcome === "interrupted") {
      store.setNotice(serverId, { text: failureLines(row, error), failed: true });
    }
  } finally {
    store.setActing(serverId, row.key, false);
  }
  await store.read(serverId, true);
}
