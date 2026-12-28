/**
 * Правила сообщений: что записать, когда проблема началась, повторилась, стала
 * тяжелее или закончилась. Чистые функции от прежних сообщений и нового
 * состояния.
 *
 * Сообщение — запись о проблеме, а не о событии: начало, конец и повторы меняют
 * одну запись. Поэтому прыгающая служба не занимает весь список, а утром видно
 * сразу и начало, и конец.
 */
import type { MessageOutcome, ProblemLevel, ProblemPart, ServerMessage } from "@/shared/api/models";
import { compareLevels, hasEnded, partOf, type PartVerdict, type Problem, type ProblemFact } from "./rules";

/** О чём бывает сообщение. Об исправлениях и перезагрузке его нет: это сведения. */
export type MessageFact =
  | Exclude<ProblemFact, { kind: "reboot" | "fixes" }>
  /** Пропала связь с одним сервером. */
  | { kind: "connection" }
  /** Не отвечает ни один сервер: похоже, пропала сеть. */
  | { kind: "network" };

/** Сообщение с понятным фактом. */
export type Message = Omit<ServerMessage, "fact"> & { readonly fact: MessageFact };

/** Проблема, повторившаяся раньше этого срока после конца, продолжает прежнее сообщение. */
const repeatWindowMs = 60 * 60_000;
/** Сколько сообщений держать самое большее; столько же хранит бэкенд. */
const keptCount = 1000;

/** Строка ли это поле. */
function text(value: object, name: string): string | null {
  const found: unknown = Object.getOwnPropertyDescriptor(value, name)?.value;
  return typeof found === "string" ? found : null;
}

/** Число ли это поле. */
function number(value: object, name: string): number | null {
  const found: unknown = Object.getOwnPropertyDescriptor(value, name)?.value;
  return typeof found === "number" && Number.isFinite(found) ? found : null;
}

/** Факт сообщения из базы или из проблемы; `null` — такого в сообщениях не бывает или его написала другая версия. */
export function messageFact(value: unknown): MessageFact | null {
  if (typeof value !== "object" || value === null) return null;
  const kind = text(value, "kind");
  switch (kind) {
    case "disk": {
      const [mount, by, percent] = [text(value, "mount"), text(value, "by"), number(value, "percent")];
      return mount !== null && percent !== null && (by === "space" || by === "inodes") ? { kind, mount, by, percent } : null;
    }
    case "memory": {
      const [availableBytes, availablePercent] = [number(value, "availableBytes"), number(value, "availablePercent")];
      return availableBytes !== null && availablePercent !== null ? { kind, availableBytes, availablePercent } : null;
    }
    case "load": {
      const [load, cores] = [number(value, "load"), number(value, "cores")];
      return load !== null && cores !== null ? { kind, load, cores } : null;
    }
    case "service": {
      const name = text(value, "name");
      return name !== null ? { kind, name } : null;
    }
    case "container": {
      const [name, trouble] = [text(value, "name"), text(value, "trouble")];
      return name !== null && (trouble === "unhealthy" || trouble === "restarting") ? { kind, name, trouble } : null;
    }
    case "connection":
    case "network":
      return { kind };
    default:
      return null;
  }
}

/** Сохранённые сообщения, которые эта версия понимает. */
export function readable(saved: readonly ServerMessage[]): Message[] {
  return saved.flatMap((message) => {
    const fact = messageFact(message.fact);
    return fact ? [{ ...message, fact }] : [];
  });
}

/** Продолжается ли то, о чём сообщение, или это неизвестно. */
export function isOpen({ outcome }: Message): boolean {
  return outcome === "going" || outcome === "unknown";
}

/** О связи ли сообщение, а не о проблеме на сервере. */
function isAboutConnection({ fact }: Message): boolean {
  return fact.kind === "connection" || fact.kind === "network";
}

/** Список по порядку показа, без лишних. */
export function arranged(messages: readonly Message[]): Message[] {
  return [...messages].sort((one, other) => other.raisedAt - one.raisedAt || one.id.localeCompare(other.id)).slice(0, keptCount);
}

/** Что случилось: из этого получается новое сообщение или продолжается прежнее. */
interface Event {
  serverId: string | null;
  topic: string;
  level: ProblemLevel;
  fact: MessageFact;
  startedAt: number;
}

/** Записывает событие: продолжает недавно закончившееся сообщение о том же или начинает новое. */
function raise(messages: readonly Message[], event: Event, at: number): Message[] {
  const recent = messages.find(({ serverId, topic, endedAt }) => serverId === event.serverId && topic === event.topic && endedAt !== null && at - endedAt < repeatWindowMs);
  if (!recent) {
    return arranged([{ id: crypto.randomUUID(), ...event, raisedAt: at, checkedAt: at, endedAt: null, outcome: "going", times: 1, seen: false }, ...messages]);
  }
  const worst = compareLevels(event.level, recent.level) >= 0 ? { level: event.level, fact: event.fact } : {};
  const repeated: Message = { ...recent, ...worst, raisedAt: at, checkedAt: at, endedAt: null, outcome: "going", times: recent.times + 1, seen: false };
  return arranged(messages.map((message) => (message.id === recent.id ? repeated : message)));
}

/** Проблема, о которой уже есть сообщение, всё ещё здесь. `silenced` — пользователь её скрыл. */
function continued(message: Message, problem: Problem, fact: MessageFact, silenced: boolean, at: number): Message {
  const seen: Message = { ...message, outcome: "going", checkedAt: problem.seenAt };
  return compareLevels(problem.level, message.level) > 0 ? { ...seen, level: problem.level, fact, raisedAt: at, seen: silenced } : seen;
}

/** Удачное чтение части признаков. */
export interface PartReading {
  serverId: string;
  part: ProblemPart;
  before: PartVerdict;
  after: PartVerdict;
  isHidden: (problem: Problem) => boolean;
  at: number;
}

/** Сообщения после удачного чтения. */
export function followPart(messages: readonly Message[], { serverId, part, before, after, isHidden, at }: PartReading): readonly Message[] {
  let next = messages;
  for (const problem of after.problems) {
    const fact = problem.level === "notice" ? null : messageFact(problem.fact);
    if (!fact) continue;
    const silenced = isHidden(problem);
    const known = next.find((message) => message.serverId === serverId && message.topic === problem.key && isOpen(message));
    if (known) {
      const changed = continued(known, problem, fact, silenced, at);
      next = next.map((message) => (message === known ? changed : message));
      if (changed.raisedAt !== known.raisedAt) next = arranged(next);
      continue;
    }
    // Проблема не новая, а сообщения о ней нет: его удалили или её скрывали.
    const previous = before.problems.find(({ key }) => key === problem.key);
    if (silenced || (previous && compareLevels(problem.level, previous.level) <= 0)) continue;
    next = raise(next, { serverId, topic: problem.key, level: problem.level, fact, startedAt: at }, at);
  }
  return next.map((message) =>
    message.serverId === serverId && isOpen(message) && !isAboutConnection(message) && partOf(message.topic) === part && hasEnded(message.topic, after) ? finished(message, at) : message);
}

/** Сообщение о том, что закончилось: на глазах или пока сервер не проверялся. */
function finished(message: Message, at: number): Message {
  const outcome: MessageOutcome = message.outcome === "going" ? "ended" : "endedUnseen";
  return { ...message, outcome, endedAt: at };
}

/** Что известно о связи: `null` вместо сервера — не отвечает никто. */
export interface Losses {
  /** С каких пор нет связи. */
  since: ReadonlyMap<string | null, number>;
  /** Серверы, которые только что ответили. */
  answered: readonly string[];
  /** Серверы, которые до возвращения пользователя не проверяются. */
  waiting: readonly string[];
}

/** Сообщения после того, как изменилось известное о связи. */
export function followLosses(messages: readonly Message[], { since, answered, waiting }: Losses, at: number): readonly Message[] {
  /** Проверяется ли сервер сообщения. */
  const isWatched = ({ serverId }: Message): boolean => !since.has(null) && !since.has(serverId) && (serverId === null || !waiting.includes(serverId));
  let next = messages.map((message) => {
    if (!isOpen(message)) return message;
    // Пока связи нет, о самих проблемах ничего не известно.
    if (!isAboutConnection(message)) return message.outcome === "going" && !isWatched(message) ? { ...message, outcome: "unknown" as const } : message;
    if (since.has(message.serverId)) return { ...message, outcome: "going" as const, checkedAt: at };
    const isBack = message.serverId === null ? answered.length > 0 : answered.includes(message.serverId);
    return isBack ? finished(message, at) : message;
  });
  for (const [serverId, startedAt] of since) {
    if (next.some((message) => message.serverId === serverId && isAboutConnection(message) && isOpen(message))) continue;
    const kind = serverId === null ? "network" : "connection";
    next = raise(next, { serverId, topic: kind, level: "attention", fact: { kind }, startedAt }, at);
  }
  return next;
}

/** Серверы больше не проверяются: что с их проблемами дальше, неизвестно. */
export function left(messages: readonly Message[], isConnected: (serverId: string) => boolean, anyConnected: boolean): readonly Message[] {
  const isLeft = ({ serverId, outcome }: Message): boolean => outcome === "going" && !(serverId === null ? anyConnected : isConnected(serverId));
  return messages.some(isLeft) ? messages.map((message) => (isLeft(message) ? { ...message, outcome: "unknown" } : message)) : messages;
}

/** Отмечает сообщения прочитанными. */
export function marked(messages: readonly Message[], isRead: (message: Message) => boolean): readonly Message[] {
  const isNews = (message: Message): boolean => !message.seen && isRead(message);
  return messages.some(isNews) ? messages.map((message) => (isNews(message) ? { ...message, seen: true } : message)) : messages;
}
