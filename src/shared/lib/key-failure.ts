/**
 * Отказ в чтении или изменении файла SSH-ключей в виде, готовом для показа:
 * ключ словаря по коду причины и сообщение сервера как есть. Код назначает
 * бэкенд; текст сервера сюда попадает только подробностью.
 */
import type { KeyFailure, KeyReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<KeyReason>([
  "notAKey", "truncated", "severalLines", "tooLong", "privateKey", "certificate", "badOptions", "unreadable",
  "tooLarge", "noSpace", "readOnly", "missingTool", "notWritten", "restored", "damaged", "unknown",
]);

/** Отличает отказ бэкенда по ключам с известной причиной от любой другой ошибки. */
export function isKeyFailure(error: unknown): error is KeyFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "keyFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason)
    && "target" in error && typeof error.target === "string";
}

/** Отказ для показа. */
export type KeyFailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `keys.failure.${KeyReason}`;
    params: { target: string };
    /** Сообщение сервера без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Превращает ошибку чтения или изменения ключей в то, что показывает экран. */
export function describeKeyFailure(error: unknown): KeyFailureText {
  if (!isKeyFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `keys.failure.${error.reason}`, params: { target: error.target }, detail: error.detail };
}
