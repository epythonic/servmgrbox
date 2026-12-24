/**
 * Отказ в действии с контейнером, образом, томом или сетью в виде, готовом для
 * показа: ключ словаря по коду причины и сообщение Docker или Podman как есть.
 * Код назначает бэкенд; текст программы сюда попадает только подробностью.
 */
import type { ContainerFailure, ContainerReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<ContainerReason>([
  "notFound", "inUse", "nameTaken", "invalidInput", "unavailable", "notRunning", "noShell", "sudoPassword", "failed",
]);

/** Отличает известную причину от той, которую интерфейс назвать не сумеет. */
function isReason(value: unknown): value is ContainerReason {
  return typeof value === "string" && reasons.has(value);
}

/** Отличает ошибку бэкенда «отказ в действии с ресурсом» от любой другой. */
export function isContainerFailure(error: unknown): error is ContainerFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "containerFailed"
    && "reason" in error && isReason(error.reason)
    && "target" in error && typeof error.target === "string";
}

/** Отказ для показа. */
export type ContainerFailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `containers.failure.${ContainerReason}`;
    params: { target: string };
    /** Сообщение программы без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Превращает ошибку действия или чтения в то, что показывает экран. */
export function describeContainerFailure(error: unknown): ContainerFailureText {
  if (!isContainerFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `containers.failure.${error.reason}`, params: { target: error.target }, detail: error.detail };
}
