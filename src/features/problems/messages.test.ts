/** Проверки правил сообщений: каждая строка таблицы из замысла и каждый сценарий требований. */
import { describe, expect, it } from "vitest";
import type { ProblemLevel, ServerMessage } from "@/shared/api/models";
import { arranged, followLosses, followPart, left, marked, messageFact, readable, type Message, type PartReading } from "./messages";
import { nothingKnown, type PartVerdict, type Problem } from "./rules";

const minute = 60_000;

/** Диск, занятый настолько. */
const disk = (percent: number, level: ProblemLevel, seenAt: number): Problem => ({ key: "disk:/var", level, fact: { kind: "disk", mount: "/var", by: "space", percent }, seenAt });
/** Упавшая служба. */
const service = (seenAt: number): Problem => ({ key: "service:nginx.service", level: "critical", fact: { kind: "service", name: "nginx.service" }, seenAt });
/** Ответ с этими проблемами; остальное проверено. */
const verdict = (...problems: Problem[]): PartVerdict => ({ ...nothingKnown, problems });

/** Ведёт сервер через чтения и помнит прежнее, как хранилище. */
class Story {
  messages: readonly Message[] = [];
  private before: PartVerdict = nothingKnown;

  /** Удачное чтение. */
  read(at: number, after: PartVerdict, change: Partial<PartReading> = {}): this {
    this.messages = followPart(this.messages, { serverId: "a", part: "system", before: this.before, after, isHidden: () => false, at, ...change });
    this.before = after;
    return this;
  }

  /** Новый сеанс: прежнее состояние забыто. */
  reconnect(): this {
    this.messages = left(this.messages, () => false, false);
    this.before = nothingKnown;
    return this;
  }

  /** Единственное сообщение. */
  get only(): Message {
    const [message] = this.messages;
    if (!message || this.messages.length !== 1) throw new Error(`${this.messages.length} messages`);
    return message;
  }
}

describe("a message about a problem", () => {
  it("has the beginning and the end", () => {
    const story = new Story().read(0, verdict()).read(10 * minute, verdict(service(10 * minute)));
    expect(story.only).toMatchObject({ serverId: "a", topic: "service:nginx.service", level: "critical", startedAt: 10 * minute, outcome: "going", endedAt: null, times: 1, seen: false });
    story.read(25 * minute, verdict());
    expect(story.only).toMatchObject({ startedAt: 10 * minute, endedAt: 25 * minute, outcome: "ended" });
  });

  it("becomes news again when it gets worse, but not when only the number changes", () => {
    const story = new Story().read(0, verdict(disk(92, "attention", 0)));
    story.messages = marked(story.messages, () => true);
    story.read(minute, verdict(disk(93, "attention", minute)));
    expect(story.only).toMatchObject({ level: "attention", seen: true, raisedAt: 0, checkedAt: minute, fact: { percent: 92 } });
    story.read(60 * minute, verdict(disk(96, "critical", 60 * minute)));
    expect(story.only).toMatchObject({ level: "critical", seen: false, startedAt: 0, raisedAt: 60 * minute, fact: { percent: 96 } });
    // Легче стало, но не прошло: в сообщении остаётся худшее.
    story.read(70 * minute, verdict(disk(91, "attention", 70 * minute)));
    expect(story.only).toMatchObject({ level: "critical", fact: { percent: 96 }, outcome: "going" });
  });

  it("counts the repetitions within an hour", () => {
    const story = new Story().read(0, verdict());
    for (let time = 0; time < 4; time += 1) story.read((10 * time + 1) * minute, verdict(service(0))).read((10 * time + 5) * minute, verdict());
    expect(story.only).toMatchObject({ times: 4, startedAt: minute, endedAt: 35 * minute, outcome: "ended" });
    story.read(200 * minute, verdict(service(200 * minute)));
    expect(story.messages.map(({ times }) => times)).toEqual([1, 4]);
  });

  it("is not written for what the user has hidden or for mere information", () => {
    const story = new Story().read(0, verdict(service(0)), { isHidden: () => true });
    // Скрытая возвращена: она не случилась, она была.
    story.read(minute, verdict(service(minute)));
    story.read(2 * minute, verdict(service(2 * minute), { key: "fixes", level: "notice", fact: { kind: "fixes", count: 3 }, seenAt: 0 }));
    expect(story.messages).toEqual([]);
    story.read(3 * minute, verdict()).read(4 * minute, verdict(service(4 * minute)));
    expect(story.only.startedAt).toBe(4 * minute);
  });

  it("appears when a hidden problem gets worse", () => {
    const story = new Story().read(0, verdict(disk(92, "attention", 0)), { isHidden: () => true });
    expect(story.messages).toEqual([]);
    story.read(minute, verdict(disk(96, "critical", minute)));
    expect(story.only.level).toBe("critical");
  });

  it("does not come back by itself after the user has deleted it", () => {
    const story = new Story().read(0, verdict(service(0)));
    story.messages = [];
    story.read(minute, verdict(service(minute)));
    expect(story.messages).toEqual([]);
  });

  it("goes on after a new connection instead of being written twice", () => {
    const story = new Story().read(0, verdict(service(0)));
    story.messages = marked(story.messages, () => true);
    story.reconnect();
    expect(story.only).toMatchObject({ outcome: "unknown", checkedAt: 0, endedAt: null });
    story.read(100 * minute, verdict(service(100 * minute)));
    expect(story.only).toMatchObject({ outcome: "going", seen: true, times: 1 });
    story.reconnect().read(300 * minute, verdict());
    expect(story.only).toMatchObject({ outcome: "endedUnseen", endedAt: 300 * minute });
  });

  it("does not end while the check has not answered", () => {
    const story = new Story().read(0, verdict(service(0)));
    story.read(minute, { ...verdict(), unchecked: [{ check: "services", detail: "no answer" }] });
    expect(story.only.outcome).toBe("going");
    // Чужая часть о службах ничего не знает.
    story.read(2 * minute, verdict(), { part: "containers" });
    expect(story.only.outcome).toBe("going");
  });
});

describe("a message about the connection", () => {
  it("covers the time without it and leaves the problems unknown", () => {
    const story = new Story().read(0, verdict(service(0)));
    story.messages = followLosses(story.messages, { since: new Map([["a", minute]]), answered: [], waiting: [] }, 2 * minute);
    expect(story.messages.map(({ topic, outcome, startedAt }) => ({ topic, outcome, startedAt }))).toEqual([
      { topic: "connection", outcome: "going", startedAt: minute },
      { topic: "service:nginx.service", outcome: "unknown", startedAt: 0 },
    ]);
    story.messages = followLosses(story.messages, { since: new Map(), answered: ["a"], waiting: [] }, 20 * minute);
    expect(story.messages[0]).toMatchObject({ outcome: "ended", endedAt: 20 * minute });
  });

  it("is not written for a server that waits for a person, but its problems are unknown", () => {
    const story = new Story().read(0, verdict(service(0)));
    story.messages = followLosses(story.messages, { since: new Map(), answered: [], waiting: ["a"] }, 480 * minute);
    expect(story.only).toMatchObject({ topic: "service:nginx.service", outcome: "unknown", checkedAt: 0 });
  });

  it("is one for all the servers", () => {
    const since = new Map([[null, minute]]);
    let messages = followLosses([], { since, answered: [], waiting: [] }, 2 * minute);
    messages = followLosses(messages, { since, answered: [], waiting: [] }, 3 * minute);
    expect(messages).toHaveLength(1);
    expect(messages[0]).toMatchObject({ serverId: null, fact: { kind: "network" }, checkedAt: 3 * minute, outcome: "going" });
    expect(followLosses(messages, { since: new Map(), answered: ["b"], waiting: [] }, 9 * minute)[0]).toMatchObject({ outcome: "ended", endedAt: 9 * minute });
    // Отключились от всех: вернулась ли сеть, уже не узнать.
    expect(left(messages, () => false, false)[0]?.outcome).toBe("unknown");
    expect(left(messages, () => false, true)).toBe(messages);
  });
});

describe("saved messages", () => {
  /** Сообщение из базы. */
  const saved = (fact: unknown, change: Partial<ServerMessage> = {}): ServerMessage => ({ id: "m", serverId: "a", topic: "load", level: "attention", fact, startedAt: 0, raisedAt: 0, checkedAt: 0, endedAt: null, outcome: "going", times: 1, seen: true, ...change });

  it("are read only when the fact is understood", () => {
    const facts = [
      { kind: "disk", mount: "/<b>", by: "inodes", percent: 91 }, { kind: "memory", availableBytes: 1, availablePercent: 2 }, { kind: "load", load: 3, cores: 1 },
      { kind: "service", name: "x" }, { kind: "container", name: "x", trouble: "restarting" }, { kind: "connection" }, { kind: "network" },
    ];
    expect(readable(facts.map((fact) => saved(fact))).map(({ fact }) => fact)).toEqual(facts);
    for (const strange of [null, "text", {}, { kind: "reboot" }, { kind: "disk", mount: "/" }, { kind: "container", name: "x", trouble: "later" }, { kind: "load", load: "3", cores: 1 }]) expect(messageFact(strange)).toBeNull();
  });

  it("are kept in the order of the news and no more than a thousand", () => {
    const many = Array.from({ length: 1005 }, (_, index) => ({ ...saved({ kind: "network" }, { id: `m${index}`, raisedAt: index }), fact: { kind: "network" as const } }));
    const kept = arranged(many);
    expect(kept).toHaveLength(1000);
    expect(kept[0]?.id).toBe("m1004");
  });
});
