/** Проверки журналов панели: пауза, продолжение после обрыва, выбор другого журнала и закрытие. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { LogOutput, LogStreamClosed, LogStreamStarted } from "@/shared/api/models";
import type { LogLaunch } from "@/shared/api/logs";
import { useLogs } from "./store";

const api = vi.hoisted(() => ({
  startLogStream: vi.fn<(request: LogLaunch) => Promise<LogStreamStarted>>(),
  closeLogStream: vi.fn<(id: string) => void>(),
  confirmLogOutput: vi.fn<(id: string) => void>(),
  output: (value: LogOutput): void => { void value; },
  closed: (value: LogStreamClosed): void => { void value; },
}));
vi.mock("@/shared/api/logs", () => ({
  ...api,
  onLogOutput: (handler: (value: LogOutput) => void) => { api.output = handler; },
  onLogClosed: (handler: (value: LogStreamClosed) => void) => { api.closed = handler; },
}));
vi.mock("@/shared/api/operations", () => ({ cancelRead: vi.fn() }));

/** Даёт обещаниям разойтись. */
const settle = (): Promise<void> => new Promise((resolve) => { setTimeout(resolve, 0); });
/** Идентификатор последнего начатого слежения. */
const lastSession = (): string => api.startLogStream.mock.lastCall?.[0].sessionId ?? "";

/** Вкладка `t` с системным журналом, который открылся. */
async function opened() {
  const store = useLogs();
  await store.watch();
  store.add("t", "a", { kind: "system" });
  await settle();
  return store;
}

describe("logs", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setActivePinia(createPinia());
    api.startLogStream.mockImplementation(({ sessionId }) => Promise.resolve({ sessionId, origin: { kind: "journal" }, partial: false }));
  });

  it("collects lines while paused and shows them all afterwards", async () => {
    const store = await opened();
    const sessionId = lastSession();
    api.output({ sessionId, text: "one\n", dropped: 0 });
    store.setPaused("t", true);
    api.output({ sessionId, text: "two\nthree\n", dropped: 0 });
    expect(store.viewOf("t")).toMatchObject({ state: "live", paused: true, waiting: 2 });
    expect(store.viewOf("t")?.rows).toHaveLength(1);
    expect(api.confirmLogOutput).toHaveBeenCalledTimes(2);
    store.setPaused("t", false);
    expect(store.viewOf("t")?.waiting).toBe(0);
    expect(store.viewOf("t")?.rows).toHaveLength(3);
  });

  it("does not follow again on its own, and marks the place when asked to", async () => {
    const store = await opened();
    api.output({ sessionId: lastSession(), text: "before\n", dropped: 0 });
    api.closed({ sessionId: lastSession(), end: { kind: "lost", detail: "" } });
    await settle();
    expect(store.viewOf("t")?.state).toBe("ended");
    expect(api.startLogStream).toHaveBeenCalledTimes(1);
    store.resume("t");
    await settle();
    api.output({ sessionId: lastSession(), text: "after\n", dropped: 0 });
    expect(store.viewOf("t")).toMatchObject({ state: "live", end: null });
    expect(store.viewOf("t")?.rows.map(({ kind }) => kind)).toEqual(["line", "resumed", "line"]);
  });

  it("forgets the lines and the filters of the previous log", async () => {
    const store = await opened();
    store.choose("t", { level: "error" });
    await settle();
    const before = lastSession();
    api.output({ sessionId: before, text: "old\n", dropped: 0 });
    store.choose("t", { source: { kind: "file", path: "/a.log", container: null } });
    expect(api.closeLogStream).toHaveBeenCalledWith(before);
    // Запоздавшие строки прежнего журнала новому не достаются, но подтверждены.
    api.output({ sessionId: before, text: "late\n", dropped: 0 });
    await settle();
    expect(store.viewOf("t")).toMatchObject({ rows: [], level: null, state: "live" });
    expect(api.startLogStream.mock.lastCall?.[0].log).toEqual({ source: { kind: "file", path: "/a.log", container: null }, lines: 300, since: null, level: null });
  });

  it("closes a log whose tab was closed before the answer", async () => {
    const store = useLogs();
    let answer: (started: LogStreamStarted) => void = () => undefined;
    api.startLogStream.mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
    store.add("t", "a", { kind: "system" });
    const sessionId = lastSession();
    store.close("t");
    vi.clearAllMocks();
    answer({ sessionId, origin: { kind: "journal" }, partial: false });
    await settle();
    expect(api.closeLogStream).toHaveBeenCalledWith(sessionId);
    expect(store.viewOf("t")).toBeNull();
  });

  it("keeps the reason of a refusal", async () => {
    const store = useLogs();
    const failure = { kind: "logFailed", reason: "noSystemLog", detail: "" };
    api.startLogStream.mockRejectedValueOnce(failure);
    store.add("t", "a", { kind: "system" });
    await settle();
    expect(store.viewOf("t")).toMatchObject({ state: "refused", failure });
  });
});
