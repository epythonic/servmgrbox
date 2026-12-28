/**
 * Причина, по которой не удалось подключиться к серверу, в виде, готовом для
 * показа: ключ словаря по коду шага и подробность как есть. Код назначает
 * бэкенд по месту сбоя; текст сервера сюда попадает только подробностью.
 */
import type { AuthMethod, ConnectionFailure, ConnectionStep, LoginAttempt, LoginKind } from "../api/models";
import { i18n } from "../i18n";
import { errorText } from "./error-text";
import { attemptLines } from "./login-advice";

const steps: ReadonlySet<string> = new Set<ConnectionStep>(["resolve", "refused", "timeout", "unreachable", "handshake", "penalized", "authentication", "privateKey", "noSecret", "agentUnavailable", "agentKeyMissing", "agentRefused", "agentSilent"]);
/**
 * Сбои, которые без пользователя не исправить: сервер считает неудачные входы,
 * а агент каждый раз просит подтверждение. Повторяет `ConnectionStep::needs_user`.
 */
const personal: ReadonlySet<ConnectionStep> = new Set<ConnectionStep>(["penalized", "authentication", "privateKey", "noSecret", "agentUnavailable", "agentKeyMissing", "agentRefused", "agentSilent"]);

/** Отличает известный шаг от того, чего интерфейс назвать не сумеет. */
function isStep(value: unknown): value is ConnectionStep {
  return typeof value === "string" && steps.has(value);
}

/** Отличает способ входа приложения от любого другого значения. */
function isMethod(value: unknown): value is AuthMethod {
  return value === "password" || value === "privateKey" || value === "agent";
}

/** Отличает способ входа, который умеет приложение, от остального, что назвал сервер. */
function isLoginKind(value: unknown): value is LoginKind {
  return value === "password" || value === "keyboardInteractive" || value === "publicKey";
}

/** Сведения об отклонённом входе; `null`, если их нет или понять их нельзя. */
function loginOf(value: unknown): LoginAttempt | null {
  if (typeof value !== "object" || value === null) return null;
  if (!("serverId" in value) || typeof value.serverId !== "string") return null;
  if (!("username" in value) || typeof value.username !== "string") return null;
  if (!("method" in value) || !isMethod(value.method)) return null;
  const key = "key" in value && typeof value.key === "string" ? value.key : null;
  const offers = "offers" in value && Array.isArray(value.offers) ? value.offers.filter(isLoginKind) : null;
  return { serverId: value.serverId, username: value.username, method: value.method, key, offers, secondFactor: "secondFactor" in value && value.secondFactor === true };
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
  const login = "login" in error ? loginOf(error.login) : null;
  const serverId = "serverId" in error && typeof error.serverId === "string" ? error.serverId : "";
  return { kind: "connectionFailed", step: error.step, serverId, server: error.server, host: error.host, port: error.port, detail, target, message: errorText(error), login };
}

/** Нельзя ли повторять такое подключение без пользователя. */
export function needsUser(step: ConnectionStep): boolean {
  return personal.has(step);
}

/** Чтение шло при невидимом окне, а заново к серверу без пользователя не подключиться. */
export function isPersonNeeded(error: unknown): boolean {
  return typeof error === "object" && error !== null && "kind" in error && error.kind === "needsPerson";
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
    /** Чем входили, если сервер отклонил вход. */
    login: LoginAttempt | null;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Превращает ошибку подключения в то, что показывает карточка сервера. */
export function describeFailure(error: unknown): FailureText {
  const failure = connectionFailureOf(error);
  if (!failure) return { coded: false, detail: errorText(error) };
  const { step, server, host, port, target, detail, login } = failure;
  return { coded: true, key: `connect.failure.${step}`, params: { server, host, port }, target, detail, login };
}

/**
 * Абзацы для ошибки действия, у которой нет причины своего раздела. Действие
 * могло не начаться из-за подключения, и тогда названа его причина на языке
 * интерфейса; любая другая ошибка показывается своим текстом.
 */
export function failureParagraphs(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeFailure(error);
  if (!failure.coded) return [failure.detail];
  const { key, params, target, detail, login } = failure;
  return [
    t(key, params),
    ...(target ? [t("connect.failure.via", { target, server: params.server })] : []),
    ...(login ? attemptLines(login) : []),
    ...(detail ? [`${t("connect.failure.detail")}: ${detail}`] : []),
  ];
}
