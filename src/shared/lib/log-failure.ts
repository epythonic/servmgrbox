/**
 * Отказ открыть журнал в виде, готовом для показа. Код назначает бэкенд; ответ
 * сервера сюда попадает только подробностью.
 */
import type { LogFailure, LogReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<LogReason>(["noSystemLog", "noRuntime", "noCompose", "notFound", "notRunning", "noShell", "notAFile", "badPath", "badName", "needsRoot", "passwordMissing", "passwordRejected", "notStarted"]);

/** Отличает отказ журнала с известной причиной от любой другой ошибки. */
export function isLogFailure(error: unknown): error is LogFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "logFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason);
}

/** Отказ для показа: ключ словаря и ответ сервера; у прочих ошибок — их текст. */
export type LogFailureText =
  | { coded: true; key: `logs.failure.${LogReason}`; detail: string }
  | { coded: false; detail: string };

/** Превращает ошибку журнала в то, что показывает панель. */
export function describeLogFailure(error: unknown): LogFailureText {
  if (!isLogFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `logs.failure.${error.reason}`, detail: error.detail };
}
