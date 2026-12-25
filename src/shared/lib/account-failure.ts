/**
 * Отказ в чтении или изменении учётных записей и групп в виде, готовом для показа: ключ
 * словаря по коду причины и ответ сервера как есть. Код назначает бэкенд;
 * текст программ сервера сюда попадает только подробностью.
 */
import type { AccountFailure, AccountReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<AccountReason>([
  "needsRoot", "passwordMissing", "passwordRejected", "badName", "nameTaken", "groupNameTaken", "badHome", "homeExists",
  "homeParentMissing", "badShell", "shellMissing", "ownShell", "badPassword", "groupMissing", "isRoot", "isActive",
  "isSystem", "isNetwork", "busy", "primaryGroup", "adminGroup", "toolMissing", "changed", "notApplied", "rejected", "notStarted",
]);

/** Отличает отказ бэкенда по учётным записям с известной причиной от любой другой ошибки. */
export function isAccountFailure(error: unknown): error is AccountFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "accountFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason)
    && "target" in error && typeof error.target === "string";
}

/** Отказ для показа. */
export type AccountFailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `accounts.failure.${AccountReason}`;
    params: { target: string };
    /** Ответ сервера без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Превращает ошибку чтения или изменения учётных записей в то, что показывает экран. */
export function describeAccountFailure(error: unknown): AccountFailureText {
  if (!isAccountFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `accounts.failure.${error.reason}`, params: { target: error.target }, detail: error.detail };
}
