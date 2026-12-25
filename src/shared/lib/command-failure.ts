/**
 * Отказ сохранить или запустить команду пользователя в виде, готовом для
 * показа. Код назначает бэкенд; ответ сервера сюда попадает только
 * подробностью. Код завершения самой команды — не отказ, а исход.
 */
import type { CommandFailure, CommandReason } from "../api/models";
import { errorText } from "./error-text";
import { OperationCancelledError } from "./operation-queue";

const reasons: ReadonlySet<string> = new Set<CommandReason>(["empty", "tooLong", "badText", "needsRoot", "passwordMissing", "passwordRejected", "noSetsid", "notStarted"]);

/** Отличает отказ бэкенда по команде с известной причиной от любой другой ошибки. */
export function isCommandFailure(error: unknown): error is CommandFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "commandFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason);
}

/** Отказ для показа: ключ словаря и ответ сервера; у прочих ошибок — их текст. */
export type CommandFailureText =
  | { coded: true; key: `commands.failure.${CommandReason}`; detail: string }
  | { coded: false; detail: string };

/** Превращает ошибку команды в то, что показывает экран. */
export function describeCommandFailure(error: unknown): CommandFailureText {
  if (error instanceof OperationCancelledError) return { coded: false, detail: "" };
  if (!isCommandFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `commands.failure.${error.reason}`, detail: error.detail };
}
