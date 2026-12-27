/**
 * Отказ сохранить или удалить сервер в виде, готовом для показа: слова по коду
 * причины и сообщение базы как есть.
 */
import type { ServerFailure, ServerField, ServerReason } from "../api/models";
import { i18n } from "../i18n";
import { describeCredentialError, type FailureWords } from "./credential-failure";

const reasons: ReadonlySet<string> = new Set<ServerReason>(["empty", "badPort", "badHost", "notesTooLong", "tooLong", "badDate", "futureDate", "jumpCycle", "jumpGone", "jumpRefused", "gone", "notWritten"]);
const fields: ReadonlySet<string> = new Set<ServerField>(["name", "host", "port", "username", "keyPath", "agentKey", "jumpHost", "notes", "responsible", "hosting", "backupPlace", "backupCheckedOn", "caution"]);

/** Отличает отказ по серверу с известной причиной от любой другой ошибки. */
export function isServerFailure(error: unknown): error is ServerFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "serverFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason)
    && "field" in error && (error.field === null || (typeof error.field === "string" && fields.has(error.field)))
    && "detail" in error && typeof error.detail === "string";
}

/** Называет любую ошибку сохранения или удаления: отказать могло и хранилище паролей. */
export function describeServerError(error: unknown): FailureWords {
  if (!isServerFailure(error)) return describeCredentialError(error);
  return { title: i18n.global.t(`servers.failure.${error.reason}`), detail: error.detail };
}
