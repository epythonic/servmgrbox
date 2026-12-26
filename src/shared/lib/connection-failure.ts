/**
 * Причина, по которой не удалось подключиться к серверу, в виде, готовом для
 * показа: ключ словаря по коду шага и подробность как есть. Код назначает
 * бэкенд по месту сбоя; текст сервера сюда попадает только подробностью.
 */
import type { ConnectionFailure, ConnectionStep } from "../api/models";
import { errorText } from "./error-text";

const steps: ReadonlySet<string> = new Set<ConnectionStep>(["resolve", "refused", "timeout", "unreachable", "handshake", "penalized", "authentication", "privateKey", "noSecret"]);

/** Отличает известный шаг от того, чего интерфейс назвать не сумеет. */
function isStep(value: unknown): value is ConnectionStep {
  return typeof value === "string" && steps.has(value);
}

/**
 * Читает ошибку бэкенда как причину сбоя подключения. `null` — это другая
 * ошибка или причина с шагом, которого интерфейс не знает: её показывают
 * своим текстом.
 */
export function connectionFailureOf(error: unknown): ConnectionFailure | null {
  if (typeof error !== "object" || error === null) return null;
  if (!("kind" in error) || error.kind !== "connectionFailed") return null;
  if (!("step" in error) || !isStep(error.step)) return null;
  if (!("server" in error) || typeof error.server !== "string") return null;
  if (!("host" in error) || typeof error.host !== "string") return null;
  if (!("port" in error) || typeof error.port !== "number") return null;
  const detail = "detail" in error && typeof error.detail === "string" ? error.detail : "";
  const target = "target" in error && typeof error.target === "string" ? error.target : null;
  return { kind: "connectionFailed", step: error.step, server: error.server, host: error.host, port: error.port, detail, target, message: errorText(error) };
}

/** Причина сбоя для показа. */
export type FailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `connect.failure.${ConnectionStep}`;
    /** Сервер, на котором подключение прервалось, и его адрес. */
    params: { server: string; host: string; port: number };
    /** Сервер, к которому подключались, если прервалось на промежуточном. */
    target: string | null;
    /** Сообщение системы или сервера без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Превращает ошибку подключения в то, что показывает карточка сервера. */
export function describeFailure(error: unknown): FailureText {
  const failure = connectionFailureOf(error);
  if (!failure) return { coded: false, detail: errorText(error) };
  const { step, server, host, port, target, detail } = failure;
  return { coded: true, key: `connect.failure.${step}`, params: { server, host, port }, target, detail };
}
