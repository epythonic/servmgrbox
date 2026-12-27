/**
 * Отказ выгрузить или загрузить список серверов в виде, готовом для показа: слова
 * по коду причины и сообщение системы как есть.
 */
import type { ServerListFailure, ServerListReason } from "../api/models";
import { i18n } from "../i18n";
import type { FailureWords } from "./credential-failure";
import { describeServerError } from "./server-failure";

const reasons: ReadonlySet<string> = new Set<ServerListReason>(["tooShort", "notList", "tooNew", "tooLarge", "damaged", "notOpened", "changed", "notRead", "notWritten"]);

/** Отличает отказ о файле с известной причиной от любой другой ошибки. */
function isServerListFailure(error: unknown): error is ServerListFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "serverListFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason)
    && "detail" in error && typeof error.detail === "string";
}

/** Отказано ли именно по этой причине. */
export function isListRefusal(error: unknown, reason: ServerListReason): boolean {
  return isServerListFailure(error) && error.reason === reason;
}

/** Называет любую ошибку выгрузки и загрузки: отказать могла и база приложения. */
export function describeServerListError(error: unknown): FailureWords {
  if (!isServerListFailure(error)) return describeServerError(error);
  return { title: i18n.global.t(`servers.file.failure.${error.reason}`), detail: error.detail };
}
