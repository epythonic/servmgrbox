/**
 * Отказ терминала в виде, готовом для показа. Код назначает бэкенд; ответ
 * сервера сюда попадает только подробностью.
 */
import type { TerminalFailure, TerminalReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<TerminalReason>(["refused", "notStarted", "gone", "inputFull"]);

/** Отличает отказ терминала с известной причиной от любой другой ошибки. */
export function isTerminalFailure(error: unknown): error is TerminalFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "terminalFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason);
}

/** Отказ для показа: ключ словаря и ответ сервера; у прочих ошибок — их текст. */
export type TerminalFailureText =
  | { coded: true; key: `terminal.failure.${TerminalReason}`; detail: string }
  | { coded: false; detail: string };

/** Превращает ошибку терминала в то, что показывает панель. */
export function describeTerminalFailure(error: unknown): TerminalFailureText {
  if (!isTerminalFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `terminal.failure.${error.reason}`, detail: error.detail };
}
