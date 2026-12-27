/**
 * Что сказать о входе, который сервер отклонил, и чем его исправить. Все советы
 * следуют из известного: чем входили и что сервер принимает. Почему он отказал,
 * сервер не говорит, поэтому предположения остаются советами проверить.
 */
import type { AuthMethod, LoginAttempt, LoginKind, ServerField } from "../api/models";
import { i18n } from "../i18n";

/** Чем форма сервера откроется: поле для курсора и, если его меняют, способ входа. */
export interface LoginCorrection {
  field: Extract<ServerField, "username" | "keyPath" | "agentKey"> | "password";
  method?: Exclude<AuthMethod, "agent">;
}

/** Кнопка карточки: её название в словаре и то, что она откроет. */
export interface LoginFix {
  name: "username" | "password" | "key" | "byPassword" | "byKey";
  correction: LoginCorrection;
}

/** Что известно о причине: способ не подходит или задан вопрос, на который приложение не отвечает. */
export type LoginBarrier = "passwordNotAccepted" | "keyNotAccepted" | "secondFactor";

/** Советы по отклонённому входу. */
export interface LoginAdvice {
  barrier: LoginBarrier | null;
  /** Что сервер принимает из того, что умеет приложение. */
  accepts: "unknown" | "none" | "password" | "key" | "both";
  /** Что проверить, по порядку. Пусто, если входить этим способом и не начинали. */
  checks: readonly ("username" | "root" | "password" | "keyAdded" | "severalSteps")[];
  /** Чем исправить, от самого вероятного. */
  fixes: readonly LoginFix[];
}

/** Способы сервера в словах приложения: на его вопросы оно отвечает паролем. */
function acceptedOf(offers: readonly LoginKind[] | null): LoginAdvice["accepts"] {
  if (!offers) return "unknown";
  const key = offers.includes("publicKey");
  const password = offers.some((kind) => kind !== "publicKey");
  if (key && password) return "both";
  if (key) return "key";
  return password ? "password" : "none";
}

/** Выбирает, что сказать об этой попытке и что предложить. */
export function loginAdvice({ method, username, offers, secondFactor }: LoginAttempt): LoginAdvice {
  const accepts = acceptedOf(offers);
  const byPassword = method === "password";
  const other: LoginFix = byPassword
    ? { name: "byKey", correction: { field: "keyPath", method: "privateKey" } }
    : { name: "byPassword", correction: { field: "password", method: "password" } };
  // Другой способ предлагается, только если сервер сам его назвал.
  const switchable = accepts === "both" || accepts === (byPassword ? "key" : "password") ? [other] : [];
  const mismatch = accepts === "none" || accepts === (byPassword ? "key" : "password");
  if (mismatch) return { barrier: byPassword ? "passwordNotAccepted" : "keyNotAccepted", accepts, checks: [], fixes: switchable };
  // Сервер, которому нужны и ключ, и пароль, до входа называет только первый
  // из них, а принятый первый шаг выглядит обычным отказом.
  const first = accepts === "key" || accepts === "password";
  return {
    barrier: secondFactor ? "secondFactor" : null,
    accepts,
    checks: ["username", ...(username === "root" ? ["root" as const] : []), byPassword ? "password" : "keyAdded", ...(first && !secondFactor ? ["severalSteps" as const] : [])],
    fixes: [
      { name: "username", correction: { field: "username" } },
      byPassword
        ? { name: "password", correction: { field: "password" } }
        : { name: "key", correction: { field: method === "agent" ? "agentKey" : "keyPath" } },
      ...switchable,
    ],
  };
}

/** Кем и чем входили и почему это не могло удаться: то, что видно в любом окне с причиной. */
export function attemptLines(attempt: LoginAttempt): string[] {
  const { t } = i18n.global;
  const { barrier } = loginAdvice(attempt);
  return [
    t(`connect.login.attempt.${attempt.method}`, { username: attempt.username, key: attempt.key ?? "" }),
    ...(barrier ? [t(`connect.login.barrier.${barrier}`)] : []),
  ];
}
