/**
 * Отказ в чтении или изменении crontab в виде, готовом для показа: ключи
 * словаря по коду причины и сообщение сервера как есть. Код назначает бэкенд;
 * текст сервера сюда попадает только подробностью.
 */
import type { CronFailure, CronField, CronReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<CronReason>([
  "fieldCount", "nickname", "field", "command", "notText", "readOnly", "noCrontab", "unreadable",
  "tooLarge", "missingTool", "notSent", "rejected", "restored", "damaged", "unknown",
]);

/** Отличает отказ бэкенда по crontab с известной причиной от любой другой ошибки. */
export function isCronFailure(error: unknown): error is CronFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "cronFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason)
    && "target" in error && typeof error.target === "string";
}

/** Отказ для показа. */
export type CronFailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `cron.failure.${CronReason}`;
    params: { target: string };
    /** Ключ с названием поля расписания: его перевод подставляется в причину. */
    field: `cron.field.${CronField}` | null;
    /** Совет; `suggestion` — готовая запись, если она есть. */
    hint: { key: "cron.hint.sundayIsZero" | "cron.hint.stepNeedsRange"; params: { suggestion: string } } | null;
    /** Сообщение сервера без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Перевод по ключу словаря. */
type Translate = (key: string, params: Record<string, string>) => string;

/** Причина с названием поля и совет, если он есть, — предложениями. */
export function cronFailureWords(failure: Extract<CronFailureText, { coded: true }>, t: Translate): string[] {
  return [
    t(failure.key, { ...failure.params, field: failure.field ? t(failure.field, {}) : "" }),
    ...(failure.hint ? [t(failure.hint.key, failure.hint.params)] : []),
  ];
}

/** Превращает ошибку чтения или изменения crontab в то, что показывает экран. */
export function describeCronFailure(error: unknown): CronFailureText {
  if (!isCronFailure(error)) return { coded: false, detail: errorText(error) };
  const { hint } = error;
  return {
    coded: true,
    key: `cron.failure.${error.reason}`,
    params: { target: error.target },
    field: error.field && `cron.field.${error.field}`,
    hint: hint && { key: `cron.hint.${hint.kind}`, params: { suggestion: hint.kind === "stepNeedsRange" ? hint.suggestion : "" } },
    detail: error.detail,
  };
}
