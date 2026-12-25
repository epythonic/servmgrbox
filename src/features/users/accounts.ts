/**
 * Чистые правила экрана «Пользователи и группы»: отбор и поиск, слова о входе,
 * что с записью можно сделать, вопросы и итоги. Сервер здесь не спрашивается.
 */
import type { AccountGroup, AccountLogin, AccountLogins, AccountOutcome, AccountUser, HomeObstacle, LoginState } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import { matchesQuery } from "@/shared/lib/keyboard-layout";
import type { Notice } from "@/shared/lib/notice";
import type { ConfirmRequest } from "@/shared/ui/confirm";

/** Через сколько экран перечитывает записи: чтение входа — запуск sudo на сервере. */
export const refreshPeriodMs = 30_000;

/** Что показывает экран. */
export type AccountTab = "users" | "groups";
/** Какие записи показаны. */
export const accountFilters = ["regular", "system", "all"] as const;
export type AccountFilter = (typeof accountFilters)[number];

/** Группы, участник которых может стать root. */
const powerGroups: ReadonlySet<string> = new Set(["sudo", "wheel", "admin", "docker"]);

/** Те из групп, что дают полную власть над сервером. */
export function powerOf(names: readonly string[]): string[] {
  return names.filter((name) => powerGroups.has(name));
}

/**
 * Состояние входа неизвестно, пока пользователь не исправит подключение.
 * Повторять чтение по расписанию нельзя: каждое снова отправило бы на сервер
 * отвергнутый пароль sudo, и учётную запись могли бы заблокировать.
 */
export function needsUser(logins: AccountLogins | null): boolean {
  return logins?.status === "unknown";
}

/** Что сказать о входе: состояние с сервера или оболочка, которая закрывает его первой. */
export type LoginWord = LoginState | "shell" | "shellMissing";

/** Прочитанное состояние входа записи; `null`, если его нет. */
export function loginOf(user: AccountUser, logins: AccountLogins | null): AccountLogin | null {
  return logins?.status === "read" ? logins.logins.find((login) => login.name === user.name) ?? null : null;
}

/** Одно слово о входе. Оболочка видна и без root, поэтому известна всегда. */
export function loginWord(user: AccountUser, login: AccountLogin | null): LoginWord {
  if (user.shellState === "missing") return "shellMissing";
  if (user.shellState === "noLogin") return "shell";
  return login?.state ?? "unknown";
}

/** Объяснение этого слова одной фразой. */
export function loginNote(user: AccountUser, login: AccountLogin | null): string {
  const { t } = i18n.global;
  const word = loginWord(user, login);
  if (word === "unknown" && !login) return t("accounts.loginNote.unread");
  return t(`accounts.loginNote.${word}`, { shell: user.shell, date: login?.expiresOn ?? "" });
}

/** Закрывает ли блокировка ещё что-нибудь: нет, если запись уже закрыта целиком. */
export function canLock(login: AccountLogin | null): boolean {
  return !["locked", "expired", "noPassword"].includes(login?.state ?? "");
}

/** Вернёт ли что-нибудь разблокировка: и запись целиком, и один пароль, когда ключ пускает. */
export function canUnlock(login: AccountLogin | null): boolean {
  return !canLock(login) || login?.passwordLocked === true;
}

/** Что новый пароль сделает со входом: оставит закрытым, откроет закрытый или ничего особенного. */
export function passwordEffect(login: AccountLogin | null): "staysClosed" | "opens" | null {
  if (login?.passwordLocked || login?.expired) return "staysClosed";
  return login?.state === "locked" ? "opens" : null;
}

/** Все группы пользователя, основная первой. */
export function groupsOf({ primaryGroup, supplementaryGroups }: AccountUser): string[] {
  return [...(primaryGroup === null ? [] : [primaryGroup]), ...supplementaryGroups];
}

/** Все участники группы: и записанные в ней, и те, для кого она основная. */
export function membersOf({ members, primaryOf }: AccountGroup): string[] {
  return [...new Set([...primaryOf, ...members])];
}

/** Подходит ли запись под отбор. Root — администратор, а не служба, поэтому он среди обычных. */
function fits(record: { system: boolean }, isRoot: boolean, filter: AccountFilter): boolean {
  if (filter === "all") return true;
  return (filter === "system") === (record.system && !isRoot);
}

/** Пользователи под отбор и поиск в порядке сервера. */
export function visibleUsers(users: readonly AccountUser[], query: string, filter: AccountFilter): AccountUser[] {
  return users.filter((user) => fits(user, user.uid === 0, filter)
    && matchesQuery([user.name, String(user.uid), user.home, user.shell, ...groupsOf(user)].join(" "), query));
}

/** Группы под отбор и поиск. */
export function visibleGroups(groups: readonly AccountGroup[], query: string, filter: AccountFilter): AccountGroup[] {
  return groups.filter((group) => fits(group, group.gid === 0, filter)
    && matchesQuery([group.name, String(group.gid), ...membersOf(group)].join(" "), query));
}

/** Можно ли удалить и заблокировать запись, и если нет — почему. */
export function userLimit(user: AccountUser): "isRoot" | "isActive" | "isNetwork" | "isSystem" | null {
  if (user.protection === "root") return "isRoot";
  if (user.protection === "active") return "isActive";
  if (!user.local) return "isNetwork";
  return user.system ? "isSystem" : null;
}

/** Что добавится и что уберётся, если список групп `before` заменить на `after`. */
export function groupChange(before: readonly string[], after: readonly string[]): { added: string[]; removed: string[] } {
  return { added: after.filter((name) => !before.includes(name)), removed: before.filter((name) => !after.includes(name)) };
}

/** Почему домашний каталог останется, в середине фразы. */
export function obstacleWords(reason: HomeObstacle, other: string | null): string {
  return i18n.global.t(`accounts.obstacle.${reason}`, { other: other ?? "" });
}

/** Вопрос перед блокировкой. */
export function lockQuestion(user: AccountUser, login: AccountLogin | null): ConfirmRequest {
  const { t } = i18n.global;
  return {
    title: t("accounts.confirm.lockTitle", { name: user.name }),
    text: [
      t("accounts.confirm.lockText"), t("accounts.confirm.lockCron"),
      ...(login?.expiresOn ? [t("accounts.confirm.lockExpiry", { date: login.expiresOn })] : []),
    ],
    confirmLabel: t("accounts.confirm.lock"),
    cancelLabel: t("accounts.confirm.cancel"),
  };
}

/** Вопрос перед удалением группы. */
export function groupRemovalQuestion(group: AccountGroup): ConfirmRequest {
  const { t } = i18n.global;
  const members = membersOf(group);
  return {
    title: t("accounts.confirm.groupTitle", { name: group.name }),
    text: [
      members.length ? t("accounts.confirm.groupMembers", { names: members.join(", ") }) : t("accounts.confirm.groupEmpty"),
      t("accounts.confirm.groupFiles", { gid: group.gid }),
      ...(group.system ? [t("accounts.details.systemGroup")] : []),
    ],
    confirmLabel: t("accounts.confirm.removeGroup"),
    cancelLabel: t("accounts.confirm.cancel"),
  };
}

/** Вопрос, без ответа на который бэкенд изменение не делает; `null`, если согласия не нужно. */
export function consentQuestion(outcome: AccountOutcome, name: string): ConfirmRequest | null {
  const { t } = i18n.global;
  if (outcome.status === "adminAccessAtRisk") {
    return {
      title: t("accounts.confirm.adminTitle"),
      text: [t("accounts.confirm.adminText", { name, names: outcome.groups.join(", ") }), t("accounts.confirm.adminNow")],
      confirmLabel: t("accounts.confirm.adminAgree"), cancelLabel: t("accounts.confirm.adminKeep"), danger: true,
    };
  }
  if (outcome.status === "ownPassword") {
    return {
      title: t("accounts.confirm.ownPasswordTitle"),
      text: [t("accounts.confirm.ownPasswordText", { name })],
      confirmLabel: t("accounts.confirm.ownPasswordAgree"), cancelLabel: t("accounts.confirm.ownPasswordKeep"), danger: true,
    };
  }
  return null;
}

/** Что сделано, если всё удалось; ключ — последнее слово в `accounts.outcome`. */
export type DoneWord = "created" | "createdKey" | "removed" | "locked" | "unlocked" | "password" | "ownPassword" | "shell" | "groups" | "groupCreated" | "groupRemoved";

/** Итог изменения словами. */
export function outcomeNotice(outcome: AccountOutcome, done: DoneWord, name: string): Notice {
  const { t } = i18n.global;
  const answer = (detail: string): string[] => (detail ? [`${t("operations.serverMessage")}: ${detail}`] : []);
  switch (outcome.status) {
    case "done": return { text: [t(`accounts.outcome.${done}`, { name })], failed: false };
    case "keyOnly": return { text: [t("accounts.outcome.keyOnly", { name })], failed: false };
    case "stillClosed": return { text: [t("accounts.outcome.stillClosed", { name })], failed: false };
    case "passwordOnly": return { text: [t("accounts.outcome.passwordOnly", { name })], failed: true };
    case "ownPassword":
    case "adminAccessAtRisk": return { text: [t("accounts.outcome.needsConsent", { name })], failed: true };
    case "rolledBack": return { text: [t("accounts.outcome.rolledBack", { name }), ...answer(outcome.detail)], failed: true };
    case "homeKept": return {
      text: [t("accounts.outcome.homeKept", { name, path: outcome.path, reason: obstacleWords(outcome.reason, null) }), ...answer(outcome.detail)],
      failed: true,
    };
    case "partlyChanged": return {
      text: [t("accounts.outcome.partlyChanged", { name, names: outcome.groups.join(", ") || t("accounts.outcome.noGroups") }), ...answer(outcome.detail)],
      failed: true,
    };
    case "createdPartly": return {
      text: [t("accounts.outcome.createdPartly", { name }), ...outcome.missing.map((part) => t(`accounts.outcome.missing.${part}`)), ...answer(outcome.detail)],
      failed: true,
    };
    case "unverified": return { text: [t("accounts.outcome.unverified", { name }), ...answer(outcome.detail)], failed: true };
  }
}
