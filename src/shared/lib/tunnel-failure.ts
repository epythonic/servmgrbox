/**
 * Отказ туннеля в виде, готовом для показа: слова по коду причины и сообщение
 * системы или сервера как есть. Код назначает бэкенд; чужой текст сюда
 * попадает только подробностью.
 */
import type { TunnelFailure, TunnelReason } from "../api/models";
import { i18n } from "../i18n";
import { describeFailure } from "./connection-failure";
import { errorText } from "./error-text";
import { attemptLines } from "./login-advice";

const reasons: ReadonlySet<string> = new Set<TunnelReason>([
  "empty", "badPort", "badHost", "notLoopback", "portBusy", "portForbidden", "addressUnknown", "notListening",
  "remoteRefused", "widerThanAsked", "connection", "lost", "needsUser", "stillStopping", "other",
]);

/** Отличает отказ бэкенда по туннелю с известной причиной от любой другой ошибки. */
export function isTunnelFailure(error: unknown): error is TunnelFailure & { kind: "tunnelFailed" } {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "tunnelFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason)
    && "target" in error && typeof error.target === "string";
}

/** Отказ для показа: что случилось и сообщение системы или сервера рядом. */
export interface TunnelFailureText {
  title: string;
  /** Пусто, если добавить нечего. */
  detail: string;
}

/** Называет причину, по которой туннелем нельзя пользоваться. */
export function tunnelFailureText({ reason, target, detail, connection }: TunnelFailure): TunnelFailureText {
  const { t } = i18n.global;
  if (!connection) return { title: t(`tunnels.failure.${reason}`, { target }), detail };
  const failure = describeFailure({ kind: "connectionFailed", ...connection });
  if (!failure.coded) return { title: t("tunnels.failure.connection"), detail: failure.detail };
  const via = failure.target ? ` ${t("connect.failure.via", { target: failure.target, server: failure.params.server })}` : "";
  const login = failure.login ? `. ${attemptLines(failure.login).join(" ")}` : "";
  return { title: `${t(failure.key, failure.params)}${login}${via}`, detail: failure.detail };
}

/** Называет любую ошибку команды туннеля. */
export function describeTunnelError(error: unknown): TunnelFailureText {
  return isTunnelFailure(error) ? tunnelFailureText(error) : { title: errorText(error), detail: "" };
}
