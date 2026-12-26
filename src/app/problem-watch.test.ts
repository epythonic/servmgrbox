/** Проверки расписания поиска проблем: периоды, скрытое окно, просьба прочитать сейчас и конец действия. */
import { beforeEach, describe, expect, it } from "vitest";
import type { ProblemPart } from "@/shared/api/models";
import type { Operation } from "@/shared/lib/operation-queue";
import { createServerWatch, finishedActions, periods, suspiciousPeriodMs } from "./problem-watch";

const minute = 60_000;
let clock = 0;
let visible = true;
let suspicious = false;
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
    (part) => (part === "system" && suspicious ? suspiciousPeriodMs : periods[part]),
    { visible: () => visible, now: () => clock, setTimer: (run, delayMs) => { timer = { at: clock + delayMs, run }; return 1; }, clearTimer: () => { timer = null; } },
  );
}

beforeEach(() => {
  clock = 0;
  visible = true;
  suspicious = false;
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

  it("is silent while the window is hidden and then reads what is due", async () => {
    const own = watch();
    own.start();
    await settle();
    read = [];
    visible = false;
    own.visibilityChanged();
    await pass(10 * minute);
    expect(read).toEqual([]);
    visible = true;
    own.visibilityChanged();
    await settle();
    expect(read).toEqual(["system", "containers"]);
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
