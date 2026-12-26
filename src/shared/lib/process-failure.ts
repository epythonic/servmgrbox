/**
 * Отказ в действии с процессом в виде, готовом для показа. Код назначает
 * бэкенд; ответ сервера сюда попадает только подробностью. Процесс, который
 * сигнал получил и не закончился, — не отказ, а исход.
 */
import type { ProcessFailure, ProcessReason } from "../api/models";
import { errorText } from "./error-text";
import { OperationCancelledError } from "./operation-queue";

const reasons: ReadonlySet<string> = new Set<ProcessReason>(["gone", "zombie", "init", "kernel", "cutsAccess", "needsRoot", "passwordMissing", "passwordRejected", "failed"]);

/** Отличает отказ бэкенда по процессу с известной причиной от любой другой ошибки. */
export function isProcessFailure(error: unknown): error is ProcessFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "processFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason);
}

/** Отказ для показа: ключ словаря и ответ сервера; у прочих ошибок — их текст. */
export type ProcessFailureText =
  | { coded: true; key: `processes.failure.${ProcessReason}`; detail: string }
  | { coded: false; detail: string };

/** Превращает ошибку действия с процессом в то, что показывает экран. */
export function describeProcessFailure(error: unknown): ProcessFailureText {
  if (error instanceof OperationCancelledError) return { coded: false, detail: "" };
  if (!isProcessFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `processes.failure.${error.reason}`, detail: error.detail };
}
