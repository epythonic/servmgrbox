/**
 * Отказ в чтении или изменении пакетов в виде, готовом для показа: ключ
 * словаря по коду причины и ответ сервера как есть. Код назначает бэкенд; текст
 * менеджера пакетов сюда попадает только подробностью.
 */
import type { PackageFailure, PackageReason } from "../api/models";
import { errorText } from "./error-text";
import { OperationCancelledError } from "./operation-queue";

const reasons: ReadonlySet<string> = new Set<PackageReason>([
  "needsRoot", "passwordMissing", "passwordRejected", "unsupported", "busy", "interrupted", "changed", "badName",
  "notFound", "held", "needed", "protected", "wouldRemove", "noSpace", "listsUnavailable", "rejected",
]);

/** Отличает отказ бэкенда по пакетам с известной причиной от любой другой ошибки. */
export function isPackageFailure(error: unknown): error is PackageFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "packageFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason)
    && "names" in error && Array.isArray(error.names);
}

/** Отказ для показа. */
export type PackageFailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `packages.failure.${PackageReason}` | "packages.failure.busyUnnamed" | "packages.failure.noManager";
    params: { names: string };
    /** Ответ сервера без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть; пусто, если чтение отменили. */
  | { coded: false; detail: string };

/** Превращает ошибку чтения или изменения пакетов в то, что показывает экран. */
export function describePackageFailure(error: unknown): PackageFailureText {
  // Об отменённом чтении серверу сказать нечего.
  if (error instanceof OperationCancelledError) return { coded: false, detail: "" };
  if (!isPackageFailure(error)) return { coded: false, detail: errorText(error) };
  const { reason, names, detail } = error;
  const params = { names: names.join(", ") };
  // Кто занял менеджер, известно не всегда, а менеджера может и не быть.
  if (!names.length && reason === "busy") return { coded: true, key: "packages.failure.busyUnnamed", params, detail };
  if (!names.length && reason === "unsupported") return { coded: true, key: "packages.failure.noManager", params, detail };
  return { coded: true, key: `packages.failure.${reason}`, params, detail };
}
