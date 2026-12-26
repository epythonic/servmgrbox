/** Проверки терминалов панели: вставка, ввод по порядку, конец, новая оболочка и что оборвёт закрытие. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { TerminalClosed, TerminalJob, TerminalOutput, TerminalStarted } from "@/shared/api/models";
import type { TerminalLaunch } from "@/shared/api/terminals";
import { setLanguage } from "@/shared/i18n";
import { pasteQuestion } from "./paste";
import { useTerminals, type TerminalWish } from "./store";

const api = vi.hoisted(() => ({
  startTerminal: vi.fn<(request: TerminalLaunch) => Promise<TerminalStarted>>(),
  readTerminalJob: vi.fn<() => Promise<TerminalJob>>(),
  sendInput: vi.fn<(id: string, data: string) => Promise<void>>(),
  resizeTerminal: vi.fn(() => Promise.resolve()),
  closeTerminal: vi.fn(),
  confirmOutput: vi.fn(),
  output: (value: TerminalOutput): void => { void value; },
  closed: (value: TerminalClosed): void => { void value; },
}));
vi.mock("@/shared/api/terminals", () => ({
  ...api,
  onTerminalOutput: (handler: (value: TerminalOutput) => void) => { api.output = handler; },
  onTerminalClosed: (handler: (value: TerminalClosed) => void) => { api.closed = handler; },
}));
vi.mock("@/shared/api/operations", () => ({ cancelRead: vi.fn() }));

const shell: TerminalWish = { serverId: "a", title: null, command: null, once: false };
/** Даёт обещаниям разойтись. */
const settle = (): Promise<void> => new Promise((resolve) => { setTimeout(resolve, 0); });
/** Идентификатор последнего открытого сеанса. */
const lastSession = (): string => api.startTerminal.mock.lastCall?.[0].sessionId ?? "";

describe("a paste", () => {
  beforeEach(() => { setLanguage("en"); });

  it("of one line, or into a program that knows a paste, goes at once", () => {
    expect(pasteQuestion("ls -la", false)).toBeNull();
    expect(pasteQuestion("a\nb", true)).toBeNull();
  });

  it("of several lines is shown before it runs", () => {
    expect(pasteQuestion("rm -r a\r\necho b\n", false)?.text.slice(1)).toEqual(["rm -r a", "echo b"]);
    // Перевод строки в конце одной строки тоже выполнит её сразу.
    expect(pasteQuestion("reboot\n", false)?.text.slice(1)).toEqual(["reboot"]);
    const long = pasteQuestion(Array.from({ length: 12 }, () => "x".repeat(500)).join("\n"), false)?.text ?? [];
    expect(long).toHaveLength(10);
    expect(long[1]?.length).toBeLessThan(200);
    expect(long.at(-1)).toContain("4");
  });
});

describe("terminals", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setActivePinia(createPinia());
    api.startTerminal.mockImplementation(({ sessionId, serverId }) => Promise.resolve({ sessionId, serverId }));
    api.readTerminalJob.mockResolvedValue({ state: "idle" });
    api.sendInput.mockResolvedValue(undefined);
  });

  /** Терминал `t`, который открылся. */
  async function opened(wish = shell) {
    const store = useTerminals();
    await store.watch();
    store.add("t", wish);
    await store.start("t", 100, 30);
    return store;
  }

  it("give the output to the screen and confirm it when it is parsed", async () => {
    const store = await opened();
    const seen: string[] = [];
    let parsed: () => void = () => undefined;
    const detach = store.attach("t", (data, shown) => { seen.push(data); parsed = shown; });
    api.output({ sessionId: lastSession(), data: "hello", size: 5 });
    expect(seen).toEqual(["hello"]);
    expect(api.confirmOutput).not.toHaveBeenCalled();
    parsed();
    expect(api.confirmOutput).toHaveBeenCalledWith(lastSession(), 5);
    // Показывать негде: без подтверждения сервер остановил бы программу.
    detach();
    api.output({ sessionId: lastSession(), data: "more", size: 4 });
    expect(api.confirmOutput).toHaveBeenLastCalledWith(lastSession(), 4);
  });

  it("send what was typed in order and tell when it was lost", async () => {
    const store = await opened();
    let finish: () => void = () => undefined;
    api.sendInput.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    store.input("t", "a");
    store.input("t", "b");
    await settle();
    expect(api.sendInput.mock.calls.map(([, data]) => data)).toEqual(["a"]);
    api.sendInput.mockRejectedValueOnce({ kind: "terminalFailed", reason: "inputFull", detail: "" });
    finish();
    await settle();
    expect(store.viewOf("t")?.inputLost).toBe(true);
    store.input("t", "c");
    await settle();
    expect(store.viewOf("t")?.inputLost).toBe(false);
  });

  it("keep the tab after the end and open a new shell in it", async () => {
    const store = await opened();
    const first = lastSession();
    api.closed({ sessionId: first, end: { kind: "exited", status: 3 } });
    expect(store.viewOf("t")).toMatchObject({ state: "ended", end: { kind: "exited", status: 3 } });
    store.input("t", "ls");
    await settle();
    expect(api.sendInput).not.toHaveBeenCalled();
    await store.start("t", 100, 30);
    expect(lastSession()).not.toBe(first);
    expect(store.viewOf("t")).toMatchObject({ state: "open", end: null });
    // Запоздавший конец прежнего сеанса новый не закрывает.
    api.closed({ sessionId: first, end: { kind: "closed" } });
    expect(store.viewOf("t")?.state).toBe("open");
  });

  it("tell the size that changed while the terminal was opening", async () => {
    const store = useTerminals();
    store.add("t", shell);
    let open: () => void = () => undefined;
    api.startTerminal.mockImplementationOnce(({ sessionId, serverId }) => new Promise((resolve) => { open = () => { resolve({ sessionId, serverId }); }; }));
    const opening = store.start("t", 100, 30);
    store.resize("t", 100, 34);
    // Сеанса ещё нет: сообщать размер некому.
    expect(api.resizeTerminal).not.toHaveBeenCalled();
    open();
    await opening;
    expect(api.resizeTerminal.mock.calls).toEqual([[lastSession(), 100, 34]]);
    store.resize("t", 90, 34);
    expect(api.resizeTerminal).toHaveBeenLastCalledWith(lastSession(), 90, 34);
  });

  it("know what closing would interrupt", async () => {
    const store = await opened();
    const everything = () => store.busy(() => true);
    expect(await everything()).toEqual([]);
    api.readTerminalJob.mockResolvedValue({ state: "running", name: "vim" });
    expect(await everything()).toEqual([{ id: "t", serverId: "a", program: "vim" }]);
    api.readTerminalJob.mockRejectedValue(new Error("no answer"));
    expect(await everything()).toEqual([{ id: "t", serverId: "a", program: null }]);
    // Команду вместо оболочки спрашивать не о чем: она работает, пока не закончилась.
    store.add("c", { serverId: "b", title: "build", command: "make", once: true });
    await store.start("c", 80, 24);
    api.readTerminalJob.mockClear();
    expect(await store.busy(({ serverId }) => serverId === "b")).toEqual([{ id: "c", serverId: "b", program: "build" }]);
    expect(api.readTerminalJob).not.toHaveBeenCalled();
    api.closed({ sessionId: lastSession(), end: { kind: "exited", status: 0 } });
    expect(await store.busy(({ serverId }) => serverId === "b")).toEqual([]);
  });

  it("number the shells of one server", () => {
    const store = useTerminals();
    for (const id of ["one", "two"]) store.add(id, shell);
    store.add("other", { ...shell, serverId: "b" });
    expect(["one", "two", "other"].map((id) => store.viewOf(id)?.number)).toEqual([1, 2, 1]);
  });
});
