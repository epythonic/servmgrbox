/** Поля формы сервера: откуда берутся, чем плохи и что из них уходит на сохранение. */
import type { AuthMethod, SecretChange, SecretChanges, ServerDraft, ServerField, ServerProfile, SshConfigEntry, SshConfigJump } from "@/shared/api/models";

/** Секрет в форме. Введённое не теряется, когда передумали и вернулись к прежнему. */
export interface SecretEntry {
  mode: SecretChange["kind"];
  value: string;
}

/** Поля формы. Порт — текст: пустое поле не должно стать нулём. */
export interface ServerFields {
  name: string;
  groupName: string;
  host: string;
  port: string;
  username: string;
  authMethod: AuthMethod;
  keyPath: string;
  /** Пусто — подключаться напрямую. */
  jumpHostId: string;
  /** Через запятую. */
  tags: string;
  notes: string;
  favorite: boolean;
  secrets: Record<keyof SecretChanges, SecretEntry>;
}

/** Что решено до того, как форма открылась, и в ней не меняется. */
export interface ServerIdentity {
  /** Один и тот же при повторе сохранения: второго сервера не появится. */
  id: string;
  isNew: boolean;
  /** Сервер, с которого снимают копию. */
  secretsFrom?: string;
}

/** Поле, которое не даёт сохранить, и чем оно плохо. */
export interface FieldProblem {
  field: ServerField;
  reason: "empty" | "badPort";
}

/** Поля нового сервера. */
export function newFields(): ServerFields {
  const kept = (): SecretEntry => ({ mode: "keep", value: "" });
  return {
    name: "", groupName: "", host: "", port: "22", username: "root", authMethod: "password", keyPath: "", jumpHostId: "", tags: "", notes: "", favorite: false,
    secrets: { password: kept(), keyPassphrase: kept(), sudoPassword: kept() },
  };
}

/** Поля сохранённого сервера. Секретов бэкенд не отдаёт. */
export function fieldsOf(server: ServerProfile): ServerFields {
  return {
    ...newFields(),
    name: server.name,
    groupName: server.groupName ?? "",
    host: server.host,
    port: String(server.port),
    username: server.username,
    authMethod: server.authMethod,
    keyPath: server.keyPath ?? "",
    jumpHostId: server.jumpHostId ?? "",
    tags: server.tags.join(", "),
    notes: server.notes,
    favorite: server.favorite,
  };
}

/** Порт из текста; `null`, если это не число от 1 до 65535. */
export function portNumber(text: string): number | null {
  const port = /^\d{1,5}$/u.test(text.trim()) ? Number(text) : 0;
  return port >= 1 && port <= 65_535 ? port : null;
}

/** Поля, с которыми сохранять нет смысла. Похож ли текст на адрес, решает бэкенд. */
export function problemsOf(fields: ServerFields): FieldProblem[] {
  const required = ["name", "host", "username", ...(fields.authMethod === "privateKey" ? ["keyPath" as const] : [])] as const;
  const problems: FieldProblem[] = required.filter((field) => !fields[field].trim()).map((field) => ({ field, reason: "empty" }));
  if (portNumber(fields.port) === null) problems.push({ field: "port", reason: "badPort" });
  return problems;
}

/** Решение о секрете. Пустое поле ничего не меняет: удаляют только словом «удалить». */
function secretChange({ mode, value }: SecretEntry): SecretChange {
  if (mode === "set") return value ? { kind: "set", value } : { kind: "keep" };
  return { kind: mode };
}

/** Что уходит на сохранение. Порт уже проверен. */
export function draftOf(identity: ServerIdentity, fields: ServerFields): ServerDraft {
  const { password, keyPassphrase, sudoPassword } = fields.secrets;
  return {
    ...identity,
    name: fields.name,
    host: fields.host,
    port: portNumber(fields.port) ?? 0,
    username: fields.username,
    authMethod: fields.authMethod,
    keyPath: fields.authMethod === "privateKey" ? fields.keyPath.trim() : undefined,
    jumpHostId: fields.jumpHostId || undefined,
    groupName: fields.groupName.trim() || undefined,
    tags: fields.tags.split(",").map((tag) => tag.trim()).filter(Boolean),
    notes: fields.notes,
    favorite: fields.favorite,
    secrets: { password: secretChange(password), keyPassphrase: secretChange(keyPassphrase), sudoPassword: secretChange(sudoPassword) },
  };
}

/** Промежуточные серверы от ближнего к этому компьютеру до самого сервера включительно. */
export function routeTo(servers: readonly ServerProfile[], serverId: string): ServerProfile[] {
  const route: ServerProfile[] = [];
  let next = servers.find(({ id }) => id === serverId);
  while (next && !route.includes(next)) {
    route.unshift(next);
    const through = next.jumpHostId;
    next = servers.find(({ id }) => id === through);
  }
  return route;
}

/** Серверы, через которые можно подключаться к этому: те, чей путь не идёт через него. */
export function possibleJumps(servers: readonly ServerProfile[], serverId: string): ServerProfile[] {
  return servers.filter(({ id }) => !routeTo(servers, id).some((step) => step.id === serverId));
}

/** Сохранённый сервер, о котором говорит `ProxyJump`. */
export function findJump(servers: readonly ServerProfile[], jump: SshConfigJump): ServerProfile | null {
  const same = servers.filter(({ host, port }) => host.toLowerCase() === jump.host.toLowerCase() && port === jump.port);
  return same.find(({ username }) => jump.username === null || username === jump.username) ?? null;
}

/** О чём сказать после импорта записи `~/.ssh/config`. */
export interface ImportNotes {
  /** Настройки могли прочитаться не полностью. */
  partial: boolean;
  /** Промежуточный сервер, которого в приложении нет. */
  missingJump: string | null;
  /** Промежуточных серверов несколько, а форма выбирает один. */
  severalJumps: boolean;
}

/**
 * Заполняет поля из записи `~/.ssh/config`. Имя, группа и заметки остаются: их
 * в файле нет. Имя подставляется, только если поле пустое.
 */
export function applyEntry(fields: ServerFields, entry: SshConfigEntry, possible: readonly ServerProfile[]): ImportNotes {
  const jump = entry.jump && findJump(possible, entry.jump);
  fields.name ||= entry.alias;
  fields.host = entry.host;
  fields.port = String(entry.port);
  if (entry.username !== null) fields.username = entry.username;
  if (entry.keyPath !== null) {
    fields.authMethod = "privateKey";
    fields.keyPath = entry.keyPath;
  }
  fields.jumpHostId = jump?.id ?? "";
  return { partial: entry.partial, missingJump: entry.jump && !jump ? entry.jump.name : null, severalJumps: entry.jump?.several ?? false };
}
