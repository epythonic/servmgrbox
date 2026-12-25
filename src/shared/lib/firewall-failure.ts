/**
 * Отказ в чтении или изменении файрвола в виде, готовом для показа: ключ
 * словаря по коду причины и ответ сервера как есть. Код назначает бэкенд;
 * текст файрвола сюда попадает только подробностью.
 */
import type { FirewallFailure, FirewallReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<FirewallReason>([
  "notInstalled", "needsRoot", "passwordMissing", "passwordRejected", "badPort", "badSource", "sshPortChanged",
  "changed", "notApplied", "notRemovable", "rollbackUnavailable", "rollbackPending", "rejected", "notStarted", "unreadable",
]);

/** Отличает отказ бэкенда по файрволу с известной причиной от любой другой ошибки. */
export function isFirewallFailure(error: unknown): error is FirewallFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "firewallFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason)
    && "target" in error && typeof error.target === "string";
}

/** Отказ для показа. */
export type FirewallFailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `firewall.failure.${FirewallReason}`;
    params: { target: string };
    /** Ответ сервера без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Превращает ошибку чтения или изменения файрвола в то, что показывает экран. */
export function describeFirewallFailure(error: unknown): FirewallFailureText {
  if (!isFirewallFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `firewall.failure.${error.reason}`, params: { target: error.target }, detail: error.detail };
}
