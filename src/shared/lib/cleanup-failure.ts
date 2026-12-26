/**
 * Отказ в очистке в виде, готовом для показа. Код назначает бэкенд; ответ
 * сервера сюда попадает только подробностью. Очистка, которая ничего не
 * освободила, — не отказ, а исход.
 */
import type { CleanupFailure, CleanupReason } from "../api/models";
import { errorText } from "./error-text";
import { OperationCancelledError } from "./operation-queue";

const reasons: ReadonlySet<string> = new Set<CleanupReason>(["busy", "absent", "unavailable", "badKeep", "needsRoot", "passwordMissing", "passwordRejected", "failed"]);

/** Отличает отказ бэкенда с известной причиной от любой другой ошибки. */
export function isCleanupFailure(error: unknown): error is CleanupFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "cleanupFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason);
}

/** Отказ для показа: ключ словаря и ответ сервера; у прочих ошибок — их текст. */
export type CleanupFailureText =
  | { coded: true; key: `maintenance.cleanup.failure.${CleanupReason}`; detail: string }
  | { coded: false; detail: string };

/** Превращает ошибку очистки в то, что показывает экран. */
export function describeCleanupFailure(error: unknown): CleanupFailureText {
  if (error instanceof OperationCancelledError) return { coded: false, detail: "" };
  if (!isCleanupFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `maintenance.cleanup.failure.${error.reason}`, detail: error.detail };
}
