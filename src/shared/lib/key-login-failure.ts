/**
 * Отказ перевести сервер на SSH-ключ в виде, готовом для показа. Код причины
 * назначает бэкенд; текст сервера и системы сюда попадает только подробностью.
 */
import type { KeyLoginFailure, KeyLoginReason, KeyObstacle, KeyVerdict } from "../api/models";
import { i18n } from "../i18n";
import { failureParagraphs } from "./connection-failure";
import { describeKeyFailure } from "./key-failure";

const reasons: ReadonlySet<string> = new Set<KeyLoginReason>([
  "settingsChanged", "noKey", "noPublicHalf", "oldFormat", "phraseNeeded", "phraseWrong", "notCreated", "obstacle",
  "needsMore", "unfit", "restricted", "fileChanged", "writeLost", "loginFailed", "noShell", "notSaved",
]);

/** Отличает этот отказ с известной причиной от любой другой ошибки. */
export function isKeyLoginFailure(error: unknown): error is KeyLoginFailure {
  return typeof error === "object" && error !== null
    && "kind" in error && error.kind === "keyLoginFailed"
    && "reason" in error && typeof error.reason === "string" && reasons.has(error.reason);
}

/** Помеха, из-за которой sshd не примет ни одного ключа. */
export function obstacleText(obstacle: KeyObstacle): string {
  const { t } = i18n.global;
  if (obstacle.kind === "pubkeyOff") return t("keys.obstacle.pubkeyOff");
  if (obstacle.kind === "otherFile") return t("keys.obstacle.otherFile", { files: obstacle.files.join(", ") });
  return t(`keys.obstacle.${obstacle.kind}`, { path: obstacle.path });
}

/** Что sshd сделает с таким ключом; пусто, если сказать нечего. */
function verdictText(verdict: KeyVerdict): string[] {
  const { t } = i18n.global;
  if (verdict.kind === "works") return [];
  return [verdict.kind === "tooShort" ? t("keys.explain.tooShort", { required: verdict.required }) : t(`keys.explain.${verdict.kind}`)];
}

/** Отказ словами. */
export interface KeyLoginWords {
  /** Что случилось. */
  title: string;
  /** Почему, что осталось на сервере и каким остался вход. */
  lines: string[];
  /** Дело в фразе: причину показывают у её поля. */
  aboutPhrase: boolean;
}

/** Превращает ошибку перехода в слова. Ошибки других разделов названы их словами. */
export function describeKeyLogin(error: unknown): KeyLoginWords {
  const { t } = i18n.global;
  const stays = t("keys.switch.stays");
  const detailed = (detail: string): string[] => (detail ? [`${t("operations.serverMessage")}: ${detail}`] : []);
  if (!isKeyLoginFailure(error)) {
    const key = describeKeyFailure(error);
    if (key.coded) return { title: t(key.key, key.params), lines: [...detailed(key.detail), stays], aboutPhrase: false };
    const [title = "", ...lines] = failureParagraphs(error);
    return { title, lines: [...lines, stays], aboutPhrase: false };
  }
  const { reason, obstacle, verdict, connection, left, detail } = error;
  const cause = obstacle ? [reason === "loginFailed" ? t("keys.switch.likely", { reason: obstacleText(obstacle) }) : obstacleText(obstacle)] : [];
  return {
    title: t(`keys.switch.failure.${reason}`),
    lines: [
      ...cause,
      ...(verdict ? verdictText(verdict) : []),
      ...(connection ? failureParagraphs({ ...connection, kind: "connectionFailed" }) : []),
      ...detailed(detail),
      ...(left ? [t(left.sure ? "keys.switch.left" : "keys.switch.mayBeLeft", { path: left.path })] : []),
      stays,
    ],
    aboutPhrase: reason === "phraseNeeded" || reason === "phraseWrong",
  };
}
