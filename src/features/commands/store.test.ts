/**
 * Проверки запусков: чей это вывод, опоздавшие события, исход за спиной у
 * пользователя, согласие и забытый сеанс.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { CommandRun, SavedCommand } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
  /** Обработчики событий, на которые подписался интерфейс. */
  handlers: new Map<string, (event: { payload: unknown }) => void>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (event: string, handler: (event: { payload: unknown }) => void) => {
    tauri.handlers.set(event, handler);
    return Promise.resolve(() => undefined);
  },
}));

const disk: SavedCommand = { id: "c1", serverId: null, name: "Disk", command: "df -h", asRoot: false, ask: false };

/** Команда, дошедшая до бэкенда и ждущая ответа теста. */
interface Call {
  args: Record<string, unknown>;
  answer: (value: CommandRun) => void;
  fail: (error: unknown) => void;
}
let running: Call[] = [];

/** Законченный запуск. */
function ended(output: string, exitCode = 0): CommandRun {
  return { outcome: { status: "finished", exitCode, background: 0 }, output, dropped: 0 };
}

/** Даёт очереди и хранилищу обработать ответы. */
async function settle(): Promise<void> {
  for (let step = 0; step < 4; step += 1) await new Promise((resolve) => setTimeout(resolve, 0));
}

/** Первая из ждущих команд. */
function next(): Call {
  const call = running.shift();
  if (!call) throw new Error("no command was sent");
  return call;
}

/** Чистые модули и прочитанный список сервера `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const { setLanguage } = await import("@/shared/i18n");
  setLanguage("en");
  const { useCommands } = await import("./store");
  const actions = await import("./actions");
  const { openConfirm } = await import("@/shared/ui/confirm");
  const { operations } = await import("@/shared/api/operations");
  const sessions = await import("@/shared/api/sessions");
  const store = useCommands();
  await store.watch();
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  await store.load("a");
  /** Событие о выводе идущей операции. */
  const print = (operationId: unknown, text: string, skipped = 0): void => { tauri.handlers.get("command-output")?.({ payload: { operationId, text, skipped } }); };
  const run = (serverId = "a", id = "c1") => store.stateOf(serverId).runs.get(id);
  return { store, actions, openConfirm, operations, sessions, print, run };
}

beforeEach(() => {
  running = [];
  tauri.handlers.clear();
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command, args = {}) => {
    if (command === "connect_server") return Promise.resolve({ serverId: args.serverId, connectedAt: "now", capabilities: {} });
    if (command === "get_saved_commands") return Promise.resolve([disk]);
    if (command === "save_saved_command") return Promise.resolve(disk);
    if (command === "run_saved_command") return new Promise((resolve, reject) => { running.push({ args, answer: resolve, fail: reject }); });
    return Promise.resolve(undefined);
  });
});

describe("runs", () => {
  it("shows the output as it comes and replaces it with the final one", async () => {
    const { actions, print, run } = await setup();
    const done = actions.start("a", "Alpha", disk);
    await settle();
    const call = next();
    expect(call.args).toMatchObject({ serverId: "a", command: "df -h", asRoot: false });
    print(call.args.operationId, "fir");
    print(call.args.operationId, "st\n");
    print("someone-else", "alien\n");
    expect(run()?.live.lines).toBe("first\n");
    call.answer(ended("zero\nfirst\nlast\n", 3));
    await done;
    expect(run()).toMatchObject({ output: "zero\nfirst\nlast\n", outcome: { exitCode: 3 } });
    // Событие, опоздавшее к ответу, ничего не дописывает.
    print(call.args.operationId, "late\n");
    expect(run()?.live.lines).toBe("");
  });

  it("keeps the outcome of each server apart", async () => {
    const { actions, run } = await setup();
    const first = actions.start("a", "Alpha", disk);
    const second = actions.start("b", "Beta", disk);
    await settle();
    const [onA, onB] = [next(), next()];
    onB.answer(ended("from b"));
    onA.answer(ended("from a"));
    await Promise.all([first, second]);
    expect(run("a")?.output).toBe("from a");
    expect(run("b")?.output).toBe("from b");
  });

  it("does not start a command that is still running, and names the outcome in the list", async () => {
    const { actions, operations } = await setup();
    const done = actions.start("a", "Alpha", disk);
    await actions.start("a", "Alpha", disk);
    await settle();
    expect(running).toHaveLength(1);
    next().answer(ended("", 3));
    await done;
    expect(operations.value.results[0]).toMatchObject({ subject: "Disk", outcome: "failed", judged: true, message: "Ended with code 3." });
  });

  it("tells a refusal from an outcome", async () => {
    const { actions, run } = await setup();
    const done = actions.start("a", "Alpha", { ...disk, asRoot: true });
    await settle();
    next().fail({ kind: "commandFailed", reason: "passwordRejected", field: null, detail: "" });
    await done;
    expect(run()?.outcome).toBeNull();
    expect(run()?.refusal?.[0]).toContain("did not accept the saved password");
  });

  it("forgets a run that left the queue and everything about a closed session", async () => {
    const { store, actions, operations, sessions, run } = await setup();
    const other = { ...disk, id: "c2", name: "Other" };
    const first = actions.start("a", "Alpha", disk);
    const second = actions.start("a", "Alpha", other);
    await settle();
    expect(operations.value.active.map(({ state }) => state)).toEqual(["running", "queued"]);
    await actions.stop("a", other, true);
    await second;
    expect(run("a", "c2")).toBeUndefined();
    sessions.closeSession("a");
    expect(store.stateOf("a")).toMatchObject({ list: null });
    // Команда доходит до конца, но показывать её уже некому.
    next().answer(ended("done"));
    await first;
    expect(run()).toBeUndefined();
    expect(operations.value.results[0]?.outcome).toBe("done");
  });
});

describe("consent", () => {
  it("asks before running when the command says so", async () => {
    const { actions, openConfirm } = await setup();
    const asking = { ...disk, ask: true, asRoot: true };
    const refused = actions.start("a", "Alpha", asking);
    expect(openConfirm.value?.title).toBe("Run “Disk” on Alpha?");
    expect(openConfirm.value?.text).toEqual(["The command will run as root:", "df -h"]);
    openConfirm.value?.answer(false);
    await refused;
    await settle();
    expect(running).toHaveLength(0);
    const agreed = actions.start("a", "Alpha", asking);
    openConfirm.value?.answer(true);
    await settle();
    next().answer(ended(""));
    await agreed;
  });

  it("stops only after consent, by asking the backend", async () => {
    const { actions, openConfirm } = await setup();
    const done = actions.start("a", "Alpha", disk);
    await settle();
    const call = next();
    const cancelled = (): number => tauri.invoke.mock.calls.filter(([command, args]) => command === "cancel_operation" && args?.operationId === call.args.operationId).length;
    const kept = actions.stop("a", disk, false);
    openConfirm.value?.answer(false);
    await kept;
    expect(cancelled()).toBe(0);
    const stopped = actions.stop("a", disk, false);
    openConfirm.value?.answer(true);
    await stopped;
    expect(cancelled()).toBe(1);
    call.answer({ outcome: { status: "stopped", remains: false }, output: "", dropped: 0 });
    await done;
  });

  it("warns that a shared command disappears everywhere", async () => {
    const { actions, openConfirm } = await setup();
    const removing = actions.remove("a", disk);
    expect(openConfirm.value?.text.join()).toContain("every server");
    openConfirm.value?.answer(false);
    await removing;
    expect(tauri.invoke.mock.calls.some(([command]) => command === "delete_saved_command")).toBe(false);
  });
});
