/**
 * Отказ в действии с проектом Compose в виде, готовом для показа: ключ словаря
 * по коду причины и сообщение программы как есть. Код назначает бэкенд; текст
 * программы, который могла напечатать и сборка, сюда попадает только
 * подробностью.
 */
import type { ComposeFailure, ComposeReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<ComposeReason>([
  "notFound", "noFile", "invalidFile", "occupied", "changed", "invalidInput", "unavailable", "noCompose", "failed",
]);

/** Отличает известную причину от той, которую интерфейс назвать не сумеет. */
function isReason(value: unknown): value is ComposeReason {
  return typeof value === "string" && reasons.has(value);
}

/** Отличает ошибку бэкенда «отказ в действии с проектом Compose» от любой другой. */
export function isComposeFailure(error: unknown): error is ComposeFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "composeFailed"
    && "reason" in error && isReason(error.reason)
    && "target" in error && typeof error.target === "string";
}

/** Отказ для показа. */
export type ComposeFailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `compose.failure.${ComposeReason}`;
    params: { target: string };
    /** Сообщение программы без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Превращает ошибку действия или чтения в то, что показывает экран. */
export function describeComposeFailure(error: unknown): ComposeFailureText {
  if (!isComposeFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `compose.failure.${error.reason}`, params: { target: error.target }, detail: error.detail };
}
