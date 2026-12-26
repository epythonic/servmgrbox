/**
 * Отказ изменить автоматические обновления в виде, готовом для показа. Код
 * назначает бэкенд; ответ сервера сюда попадает только подробностью. Настройка,
 * которая записана, но не подействовала, — не отказ, а исход.
 */
import type { SecurityFailure, SecurityReason } from "../api/models";
import { errorText } from "./error-text";
import { OperationCancelledError } from "./operation-queue";

const reasons: ReadonlySet<string> = new Set<SecurityReason>(["unsupported", "programMissing", "changed", "needsRoot", "passwordMissing", "passwordRejected", "failed"]);

/** Отличает отказ бэкенда с известной причиной от любой другой ошибки. */
export function isSecurityFailure(error: unknown): error is SecurityFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "securityFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason);
}

/** Отказ для показа: ключ словаря и ответ сервера; у прочих ошибок — их текст. */
export type SecurityFailureText =
  | { coded: true; key: `security.failure.${SecurityReason}`; detail: string }
  | { coded: false; detail: string };

/** Превращает ошибку изменения настройки в то, что показывает экран. */
export function describeSecurityFailure(error: unknown): SecurityFailureText {
  if (error instanceof OperationCancelledError) return { coded: false, detail: "" };
  if (!isSecurityFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `security.failure.${error.reason}`, detail: error.detail };
}
