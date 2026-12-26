/**
 * Отказ хранилища паролей в виде, готовом для показа: слова по коду причины и
 * сообщение системы как есть. Самих паролей ни в том, ни в другом нет.
 */
import type { CredentialFailure, CredentialReason } from "../api/models";
import { i18n } from "../i18n";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<CredentialReason>(["tooShort", "notConfigured", "unsupported", "notRead", "notWritten", "notDeleted"]);

/** Отказ для показа. */
export interface FailureWords {
  title: string;
  /** Сообщение системы; пусто, если добавить нечего. */
  detail: string;
}

/** Отличает отказ хранилища с известной причиной от любой другой ошибки. */
function isCredentialFailure(error: unknown): error is CredentialFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "credentialFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason)
    && "detail" in error && typeof error.detail === "string";
}

/** Мастер-пароль не подошёл: пользователь вводит его ещё раз. */
export function isWrongPassword(error: unknown): boolean {
  return typeof error === "object" && error !== null && "kind" in error && error.kind === "masterPasswordInvalid";
}

/** Называет любую ошибку команды хранилища. */
export function describeCredentialError(error: unknown): FailureWords {
  const { t } = i18n.global;
  if (isWrongPassword(error)) return { title: t("vault.failure.wrongPassword"), detail: "" };
  if (isCredentialFailure(error)) return { title: t(`vault.failure.${error.reason}`), detail: error.detail };
  return { title: errorText(error), detail: "" };
}
