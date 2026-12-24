/**
 * Чистые правила экрана «SSH-ключи»: поиск, вид, вердикт и ограничения ключа
 * словами, вопрос об удалении. Сервер здесь не спрашивается.
 */
import type { AuthorizedKey, KeyList, KeyObstacle, KeyPreview, KeyRemoveResult, KeyRisk, KeyVerdict, SshdSettings } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import type { ConfirmRequest } from "@/shared/ui/confirm";

/** Через сколько экран перечитывает список: ключи меняют редко. */
export const refreshPeriodMs = 30_000;

/** Имя ключа для человека: комментарий, а без него — отпечаток. */
export function keyName({ comment, fingerprint }: Pick<KeyPreview, "comment" | "fingerprint">): string {
  return comment || fingerprint;
}

/** Виды ключей под привычными именами; размер добавляется, если он что-то говорит. */
const families: Readonly<Record<string, { name: string; sized: boolean }>> = {
  "ssh-ed25519": { name: "Ed25519", sized: false },
  "ssh-rsa": { name: "RSA", sized: true },
  "ssh-dss": { name: "DSA", sized: true },
  "ecdsa-sha2-nistp256": { name: "ECDSA", sized: true },
  "ecdsa-sha2-nistp384": { name: "ECDSA", sized: true },
  "ecdsa-sha2-nistp521": { name: "ECDSA", sized: true },
  "sk-ssh-ed25519@openssh.com": { name: "Ed25519-SK", sized: false },
  "sk-ecdsa-sha2-nistp256@openssh.com": { name: "ECDSA-SK", sized: false },
};

/** Вид ключа с размером: «RSA 3072». Незнакомый вид показан, как записан. */
export function kindText({ kind, bits }: Pick<KeyPreview, "kind" | "bits">): string {
  const family = families[kind];
  if (!family) return kind;
  return family.sized && bits !== null ? `${family.name} ${String(bits)}` : family.name;
}

/** Ключи под поиск в порядке файла. */
export function visibleKeys(keys: readonly AuthorizedKey[], query: string): AuthorizedKey[] {
  const wanted = query.trim().toLowerCase();
  return keys.filter((key) => [key.comment, key.kind, kindText(key), key.fingerprint, key.options].some((text) => text.toLowerCase().includes(wanted)));
}

/** Как ключ показан в таблице: `good` — пустит, `bad` — нет, `muted` — сказать нельзя. */
export interface VerdictWords {
  text: string;
  tone: "good" | "bad" | "muted";
}

/** Вердикты, при которых ключ не пускает никого, что бы ни стояло в настройках. */
const refused: ReadonlySet<KeyVerdict["kind"]> = new Set(["expired", "badOptions", "badExpiry", "tooShort", "algorithm"]);

/**
 * Ответ на «пустит ли» для ячейки таблицы. Помеха для всего файла важнее
 * годности ключа, но не прячет его собственной ошибки.
 */
export function verdictWords({ verdict }: AuthorizedKey, obstacle: KeyObstacle | null, settings: SshdSettings | null): VerdictWords {
  const { t } = i18n.global;
  if (refused.has(verdict.kind)) return { text: t(`keys.verdict.${verdict.kind}`), tone: "bad" };
  if (obstacle) return { text: t("keys.verdict.blocked"), tone: "bad" };
  if (verdict.kind === "works" && settings?.keyAlone === false) return { text: t("keys.verdict.notAlone"), tone: "muted" };
  // Без настроек известно только, что сам ключ годится.
  if (verdict.kind === "works" && !settings) return { text: t("keys.verdict.likely"), tone: "good" };
  return { text: t(`keys.verdict.${verdict.kind}`), tone: verdict.kind === "works" ? "good" : "muted" };
}

/** Что стоит объяснить о ключе, абзацами; рабочему ключу объяснения не нужны. */
export function explanations({ verdict, unknownOptions, bits }: AuthorizedKey): string[] {
  const { t } = i18n.global;
  const words = t("keys.explain.unknownOptions", { options: unknownOptions.join(", ") });
  if (verdict.kind === "works") return [];
  if (verdict.kind === "unknown") {
    if (unknownOptions.length) return [words];
    return [t(bits === null ? "keys.explain.unknownKind" : "keys.explain.unknown")];
  }
  const about = t(`keys.explain.${verdict.kind}`, { required: verdict.kind === "tooShort" ? verdict.required : 0 });
  return unknownOptions.length ? [about, words] : [about];
}

/** Срок словами. Показано время, как оно записано: пояс компьютера здесь ни при чём. */
export function expiryText({ at, utc }: { at: string; utc: boolean }): string {
  const { t, locale } = i18n.global;
  const time = new Intl.DateTimeFormat(locale.value, { dateStyle: "medium", timeStyle: "short", timeZone: "UTC" }).format(new Date(`${at}Z`));
  return t(utc ? "keys.limits.utc" : "keys.limits.serverClock", { time });
}

/** Ограничение ключа: подпись и значение. */
export interface LimitLine {
  id: "from" | "command" | "expires";
  label: string;
  value: string;
}

/** Ограничения, у которых есть значение, в порядке важности. */
export function limitLines({ limits }: Pick<KeyPreview, "limits">): LimitLine[] {
  const { t } = i18n.global;
  const line = (id: LimitLine["id"], value: string | null): LimitLine[] => (value === null ? [] : [{ id, label: t(`keys.limits.${id}`), value }]);
  return [...line("command", limits.command), ...line("from", limits.from), ...line("expires", limits.expires && expiryText(limits.expires))];
}

/** Папка, в которой лежит путь, и его имя: права пути меняют из неё. */
export function placeOf(path: string): { path: string; entry: string } {
  const slash = path.lastIndexOf("/");
  return { path: path.slice(0, slash) || "/", entry: path.slice(slash + 1) };
}

/**
 * Закрытый ли это ключ: заголовок OpenSSH, PEM или PuTTY либо начало данных
 * закрытого ключа OpenSSH. Такой текст никуда не отправляется. Сами слова
 * «private key» бывают и в комментарии открытого ключа.
 */
export function looksPrivate(text: string): boolean {
  return /\b(?:BEGIN|END) [A-Z0-9 ]*PRIVATE KEY|PuTTY-User-Key-File-|b3BlbnNzaC1rZXktdjE/u.test(text);
}

/** Записан ли тот же ключ в другой строке, на которую можно рассчитывать. */
function hasSureTwin(key: AuthorizedKey, list: KeyList): boolean {
  return list.keys.some((other) => other.id !== key.id && other.fingerprint === key.fingerprint && other.sure);
}

/** Чем грозит удаление ключа. */
export type RemovalDanger = Omit<Extract<KeyRemoveResult, { status: "needsConsent" }>, "status">;

/**
 * Чем грозит удаление, насколько это видно по списку. Правила те же, что у
 * бэкенда, но решает он: файл мог измениться.
 */
export function dangerOf(key: AuthorizedKey, list: KeyList, settings: SshdSettings | null): RemovalDanger {
  const others = list.keys.filter((other) => other.id !== key.id);
  // О ключах сверх показанных по списку судить нельзя.
  const last = !others.some((other) => other.sure) && !list.hidden;
  return {
    own: hasSureTwin(key, list) ? "no" : key.own,
    last,
    doubtful: last && others.some((other) => other.verdict.kind === "works" || other.verdict.kind === "unknown"),
    password: settings && settings.password,
  };
}

/** С чем пользователь соглашается, отвечая «да» на вопрос об этих опасностях. */
export function risksOf({ own, last }: RemovalDanger): KeyRisk[] {
  return [...(own === "no" ? [] : ["own" as const]), ...(last ? ["last" as const] : [])];
}

/** Вопрос перед удалением: один, со всеми опасностями сразу. */
export function removalQuestion(key: AuthorizedKey, list: KeyList, danger: RemovalDanger): ConfirmRequest {
  const { t } = i18n.global;
  const { own, last, doubtful, password } = danger;
  const twin = hasSureTwin(key, list);
  const passwordKey = password === null ? "passwordUnknown" : password ? "passwordOn" : "passwordOff";
  return {
    title: t(last ? (doubtful ? "keys.confirm.lastSureTitle" : "keys.confirm.lastTitle") : own === "yes" ? "keys.confirm.ownTitle" : "keys.confirm.title"),
    text: [
      [key.comment, kindText(key), key.fingerprint].filter(Boolean).join(" · "),
      ...(own === "yes" ? [t("keys.confirm.own")] : own === "unknown" ? [t("keys.confirm.ownUnknown")] : []),
      ...(last ? [t(doubtful ? "keys.confirm.lastSure" : "keys.confirm.last"), t(`keys.confirm.${passwordKey}`)] : []),
      ...(twin ? [t("keys.confirm.twin")] : own === "no" && !last ? [t("keys.confirm.plain")] : []),
    ],
    confirmLabel: t("keys.confirm.remove"),
    cancelLabel: t("keys.confirm.keep"),
    danger: own !== "no" || last,
  };
}
