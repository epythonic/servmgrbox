/** Проверки расписания поиска проблем: периоды, скрытое окно, просьба прочитать сейчас и конец действия. */
import { beforeEach, describe, expect, it } from "vitest";
import type { ProblemPart } from "@/shared/api/models";
import type { Operation } from "@/shared/lib/operation-queue";
import type { Contact } from "@/features/problems/contact";
import { createServerWatch, finishedActions, hiddenPeriodMs, periodFor, suspiciousPeriodMs } from "./problem-watch";

const minute = 60_000;
let clock = 0;
let visible = true;
let suspicious = false;
let whileHidden = false;
const answering: Contact = { okAt: 0, since: null, chainAt: null, lost: false, own: false, waiting: false };
let contact = answering;
let timer: { at: number; run: () => void } | null = null;
let read: ProblemPart[] = [];

/** Даёт чтениям закончиться. */
async function settle(): Promise<void> {
  for (let step = 0; step < 12; step += 1) await Promise.resolve();
}

/** Переводит часы вперёд, выполняя то, что назначено на это время. */
async function pass(ms: number): Promise<void> {
  const end = clock + ms;
  while (timer && timer.at <= end) {
    const { at, run } = timer;
    clock = Math.max(clock, at);
    timer = null;
    run();
    await settle();
  }
  clock = end;
}

/** Расписание с подставным временем; `reading` заменяет чтение. */
function watch(reading: (part: ProblemPart) => Promise<void> = () => Promise.resolve()) {
  return createServerWatch(
    (part) => {
      read.push(part);
      return reading(part);
    },
    (part) => periodFor(part, { visible, whileHidden, suspicious, contact }),
    { now: () => clock, setTimer: (run, delayMs) => { timer = { at: clock + delayMs, run }; return 1; }, clearTimer: () => { timer = null; } },
  );
}

beforeEach(() => {
  clock = 0;
  visible = true;
  suspicious = false;
  whileHidden = false;
  contact = answering;
  timer = null;
  read = [];
});

describe("the watch of a server", () => {
  it("reads everything at once, then by the periods", async () => {
    watch().start();
    await settle();
    expect(read).toEqual(["system", "containers", "updates"]);
    read = [];
    await pass(minute);
    expect(read).toEqual(["system", "containers"]);
    read = [];
    await pass(29 * minute);
    expect(read.filter((part) => part === "updates")).toHaveLength(1);
    expect(read.filter((part) => part === "system")).toHaveLength(29);
  });

  it("confirms the lack of memory in less than a minute", async () => {
    suspicious = true;
    watch().start();
    await settle();
    await pass(2 * suspiciousPeriodMs);
    expect(read.filter((part) => part === "system")).toHaveLength(3);
    expect(read.filter((part) => part === "containers")).toHaveLength(1);
  });

  it("is silent while the window is hidden, if the user wants so, and then reads what is due", async () => {
    const own = watch();
    own.start();
    await settle();
    read = [];
    visible = false;
    own.nudge();
    await pass(10 * minute);
    expect(read).toEqual([]);
    visible = true;
    own.nudge();
    await settle();
    expect(read).toEqual(["system", "containers"]);
  });

  it("reads the frequent parts every five minutes while the window is hidden", async () => {
    whileHidden = true;
    const own = watch();
    own.start();
    await settle();
    read = [];
    visible = false;
    own.nudge();
    await pass(60 * minute);
    expect(read.filter((part) => part === "system")).toHaveLength(12);
    expect(read.filter((part) => part === "containers")).toHaveLength(12);
    expect(read).not.toContain("updates");
    visible = true;
    own.nudge();
    await settle();
    expect(read.at(-1)).toBe("updates");
  });

  it("waits for the pulse when the timers of the page are frozen", async () => {
    whileHidden = true;
    const own = watch();
    own.start();
    await settle();
    read = [];
    visible = false;
    own.nudge();
    timer = null;
    await pass(hiddenPeriodMs - 1);
    own.nudge();
    timer = null;
    await settle();
    expect(read).toEqual([]);
    await pass(1);
    own.nudge();
    await settle();
    expect(read).toEqual(["system", "containers"]);
  });

  it("asks a silent server again in a minute and leaves alone the one that needs a person", () => {
    const hidden = { visible: false, whileHidden: true, suspicious: false };
    const silent = { ...answering, since: 1, chainAt: 1 };
    expect(periodFor("system", { ...hidden, contact: silent })).toBe(minute);
    expect(periodFor("containers", { ...hidden, contact: silent })).toBe(hiddenPeriodMs);
    expect(periodFor("system", { ...hidden, contact: { ...silent, lost: true } })).toBe(hiddenPeriodMs);
    expect(periodFor("system", { ...hidden, suspicious: true, contact: answering })).toBe(suspiciousPeriodMs);
    const waiting = { ...silent, lost: true, waiting: true };
    expect(periodFor("system", { ...hidden, contact: waiting })).toBeNull();
    expect(periodFor("system", { ...hidden, visible: true, contact: waiting })).toBe(minute);
    expect(periodFor("system", { ...hidden, suspicious: true, whileHidden: false, contact: answering })).toBeNull();
  });

  it("reads one part at a time and repeats the one asked for in the middle", async () => {
    let finish: () => void = () => undefined;
    const own = watch((part) => (part === "system" && read.length === 1 ? new Promise((resolve) => { finish = resolve; }) : Promise.resolve()));
    own.start();
    await settle();
    expect(read).toEqual(["system"]);
    own.check(["system", "containers"]);
    await settle();
    expect(read).toEqual(["system"]);
    finish();
    await settle();
    expect(read).toEqual(["system", "system", "containers", "updates"]);
  });

  it("stops together with the session", async () => {
    const own = watch();
    own.start();
    await settle();
    own.stop();
    read = [];
    await pass(10 * minute);
    own.check(["system"]);
    await settle();
    expect(read).toEqual([]);
  });

  it("goes on after a reading that threw", async () => {
    watch((part) => (part === "system" ? Promise.reject(new Error("x")) : Promise.resolve())).start();
    await settle();
    await pass(minute);
    expect(read.filter((part) => part === "system")).toHaveLength(2);
  });
});

describe("finished actions", () => {
  /** Операция очереди. */
  const operation = (id: string, change: Partial<Operation> = {}): Operation => ({ id, command: "run_service_action", kind: "long", serverId: "a", state: "running", createdAt: 0, cancelling: false, ...change });

  it("are the running actions that left the queue", () => {
    const before = [operation("1"), operation("2", { state: "queued" }), operation("3", { kind: "read" }), operation("4")];
    expect(finishedActions(before, [operation("4")]).map(({ id }) => id)).toEqual(["1"]);
  });
});
