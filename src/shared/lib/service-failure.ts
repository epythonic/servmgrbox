/**
 * Отказ в действии со службой в виде, готовом для показа: ключ словаря по коду
 * причины и сообщение systemd как есть. Код назначает бэкенд; текст сервера
 * сюда попадает только подробностью.
 */
import type { ServiceFailure, ServiceReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<ServiceReason>(["notFound", "masked", "failed", "accessUnit", "configInvalid", "invalidName", "noSystemd"]);

/** Отличает известную причину от той, которую интерфейс назвать не сумеет. */
function isReason(value: unknown): value is ServiceReason {
  return typeof value === "string" && reasons.has(value);
}

/** Отличает ошибку бэкенда «отказ в действии со службой» от любой другой. */
export function isServiceFailure(error: unknown): error is ServiceFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "serviceFailed"
    && "reason" in error && isReason(error.reason)
    && "unit" in error && typeof error.unit === "string";
}

/** Отказ для показа. */
export type ServiceFailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `services.failure.${ServiceReason}`;
    params: { unit: string };
    /** Сообщение systemd без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Превращает ошибку действия или чтения службы в то, что показывает экран. */
export function describeServiceFailure(error: unknown): ServiceFailureText {
  if (!isServiceFailure(error)) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `services.failure.${error.reason}`, params: { unit: error.unit }, detail: error.detail };
}
