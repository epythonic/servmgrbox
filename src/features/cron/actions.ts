/**
 * Запись задач cron: вопрос перед удалением, одно выполнение на сервере и итог
 * словами. Сервер и задача запоминаются в момент нажатия: что бы ни открыли
 * потом, действие относится к ним.
 */
import type { CronAction, CronForecast, CronJob } from "@/shared/api/models";
import { runLocal, runOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { cronFailureWords, describeCronFailure, isCronFailure } from "@/shared/lib/cron-failure";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { confirmAction } from "@/shared/ui/confirm";
import { normalSchedule, summaryText } from "./jobs";
import { ownJobs, useCron } from "./store";

/** Ответ бэкенда на запись: `changed` и `gone` значат, что ничего не записано. */
interface WriteAnswer {
  status: "done" | "changed" | "gone";
}

/** Набранное в форме. */
export interface JobDraft {
  /** Какую задачу заменить; `null` — добавить новую. */
  id: string | null;
  schedule: string;
  command: string;
  enabled: boolean;
}

/** Запись с неизвестным исходом: что отправляли и какие строки были до неё. */
export interface UncertainSave {
  draft: JobDraft;
  known: ReadonlySet<string>;
}

/**
 * Чем кончилось сохранение. `uncertain` — связь прервалась во время записи, и
 * задача могла быть записана.
 */
export type SaveOutcome =
  | WriteAnswer
  | { status: "cancelled" }
  | { status: "failed"; error: unknown }
  | { status: "uncertain"; error: unknown; save: UncertainSave };

/**
 * Задача, записанная сохранением с неизвестным исходом; `null`, если в списке
 * её нет. Это строка с тем же содержимым, которой раньше не было.
 */
export function landedJob(jobs: readonly CronJob[], { draft, known }: UncertainSave): CronJob | null {
  return jobs.find((job) => !known.has(job.id) && job.enabled === draft.enabled && job.command === draft.command.trim() && job.schedule === normalSchedule(draft.schedule)) ?? null;
}

/** Абзацы объяснения ошибки: причина по коду с советом и сообщение сервера как есть. */
export function failureLines(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeCronFailure(error);
  if (!failure.coded) return [failure.detail];
  return [
    ...cronFailureWords(failure, t),
    ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : []),
  ];
}

/**
 * Ближайшие запуски расписания, которое ещё набирают. Сервер не спрашивается:
 * хватает его программы и часов из показанного списка.
 */
export function forecastSchedule(serverId: string, schedule: string): Promise<CronForecast> {
  const { list, readAt } = useCron().stateOf(serverId);
  return runLocal<CronForecast>("forecast_cron_schedule", {
    schedule,
    program: list?.program ?? "other",
    clock: list?.clock ?? null,
    elapsed: readAt === null ? 0 : Math.max(0, Math.round((Date.now() - readAt) / 1000)),
  });
}

/**
 * Сохраняет набранное один раз. Ошибку не бросает: решать, что с набранным
 * делать дальше, должна форма. Список к возвращению уже перечитан.
 */
export async function saveJob(serverId: string, draft: JobDraft): Promise<SaveOutcome> {
  const cron = useCron();
  const before = ownJobs(cron.stateOf(serverId).list);
  const index = before.findIndex((job) => job.id === draft.id);
  cron.setNotice(serverId, null);
  let outcome: SaveOutcome;
  try {
    outcome = await runOperation<WriteAnswer>("save_cron_job", { serverId, input: draft }, { subject: draft.command.trim() });
  } catch (error) {
    // Бэкенд знает, началась ли замена, поэтому «отменено» значит «ничего не записано».
    outcome = error instanceof OperationCancelledError ? { status: "cancelled" } : { status: "failed", error };
    if (isCronFailure(error) && error.reason === "unknown") outcome = { status: "uncertain", error, save: { draft, known: new Set(before.map((job) => job.id)) } };
  }
  await cron.refresh(serverId);
  if (outcome.status === "done") cron.follow(serverId, draft, index < 0 ? null : index);
  return outcome;
}

/**
 * Включает, отключает или удаляет задачу. Удаление сначала спрашивает; отказ
 * ничего не отправляет. Неудача попадает в список операций сама, а на экран —
 * если сеанс сервера ещё открыт.
 */
export async function runAction(serverId: string, job: CronJob, action: CronAction): Promise<void> {
  const cron = useCron();
  const { t } = i18n.global;
  if (cron.stateOf(serverId).acting.has(job.id)) return;
  if (action === "delete" && !(await confirmAction({
    title: t("cron.confirm.deleteTitle"),
    text: [[summaryText(job.summary), job.schedule].filter(Boolean).join(" — "), job.command, t("cron.confirm.deleteText")],
    confirmLabel: t("cron.confirm.delete"),
    cancelLabel: t("cron.confirm.keep"),
  }))) return;
  const index = ownJobs(cron.stateOf(serverId).list).findIndex((own) => own.id === job.id);
  cron.setActing(serverId, job.id, true);
  cron.setNotice(serverId, null);
  let done = false;
  try {
    const { status } = await runOperation<WriteAnswer>("run_cron_action", { serverId, id: job.id, action }, { subject: job.command });
    done = status === "done";
    if (status !== "done") cron.tell(serverId, t(`cron.outcome.${status}`));
  } catch (error) {
    if (!(error instanceof OperationCancelledError)) cron.setNotice(serverId, { text: failureLines(error), failed: true });
  } finally {
    cron.setActing(serverId, job.id, false);
  }
  const wasSelected = cron.stateOf(serverId).selected === job.id;
  // Чтение, начатое до действия, вытесняется этим и прежнего состояния не вернёт.
  await cron.refresh(serverId);
  if (done && wasSelected && action !== "delete") cron.follow(serverId, job, index);
}
