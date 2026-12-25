/**
 * Отказ в перезагрузке, выключении или их отмене в виде, готовом для показа.
 * Код назначает бэкенд; ответ сервера сюда попадает только подробностью.
 */
import type { PowerFailure, PowerReason } from "../api/models";
import { errorText } from "./error-text";
import { OperationCancelledError } from "./operation-queue";

const reasons: ReadonlySet<string> = new Set<PowerReason>(["busy", "occupied", "changed", "noTimer", "held", "accessAtRisk", "badDelay", "needsRoot", "passwordMissing", "passwordRejected", "failed"]);

/** Отличает отказ бэкенда с известной причиной от любой другой ошибки. */
export function isPowerFailure(error: unknown): error is PowerFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "powerFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason);
}

/** Отказ для показа: ключ словаря и ответ сервера; у прочих ошибок — их текст. */
export type PowerFailureText =
  | { coded: true; key: `maintenance.power.failure.${PowerReason}`; detail: string }
  | { coded: false; detail: string };

/** Превращает ошибку действия с питанием в то, что показывает экран. */
export function describePowerFailure(error: unknown): PowerFailureText {
  if (error instanceof OperationCancelledError) return { coded: false, detail: "" };
  if (!isPowerFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `maintenance.power.failure.${error.reason}`, detail: error.detail };
}
