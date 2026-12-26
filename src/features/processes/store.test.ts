/** Проверки хранилища процессов: чьи это данные, за что держится выбор и чем кончается сигнал. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ProcessInfo, ProcessList } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Alpine", packageManager: "apk", initSystem: "openrc", systemd: false, docker: false, podman: false, sudo: true, journalctl: false, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "BusyBox", root: false };

/** Команда, дошедшая до бэкенда и ждущая ответа теста. */
interface Call {
  command: string;
  args: Record<string, unknown>;
  answer: (value: unknown) => void;
  fail: (error: unknown) => void;
}
let pending: Call[] = [];
let logins = 0;

/** Процесс списка. */
function process(pid: number, change: Partial<ProcessInfo> = {}): ProcessInfo {
  return {
    pid, startedTicks: 100, parent: 1, name: `p${String(pid)}`, command: null, userId: 0, user: "root", state: "sleeping", kernel: false,
    threads: 1, cpuTicks: 0, earlierCpuTicks: null, memoryBytes: 1024, guardsAccess: false, ...change,
  };
}

/** Ответ сервера с этими процессами. */
function found(processes: ProcessInfo[]): ProcessList {
  return { processes, uptimeSeconds: 1000, earlierUptimeSeconds: null, ticksPerSecond: 100, cores: 4, memoryTotalBytes: null, ownOnly: false };
}

/** Даёт очереди и хранилищу обработать ответы. */
async function settle(): Promise<void> {
  for (let step = 0; step < 5; step += 1) await new Promise((resolve) => setTimeout(resolve, 0));
}

/** Ждущая ответа команда этого сервера. */
function waiting(command: string, serverId = "a"): Call {
  const index = pending.findIndex((call) => call.command === command && call.args.serverId === serverId);
  const [call] = index < 0 ? [] : pending.splice(index, 1);
  if (!call) throw new Error(`${command} of ${serverId} was not called`);
  return call;
}

/** Чистые модули и подключённые серверы `a` и `b`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { useProcesses } = await import("./store");
  const { endProcess } = await import("./actions");
  const { openConfirm } = await import("@/shared/ui/confirm");
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  const store = useProcesses();
  /** Одно чтение списка сервера `a`. */
  const read = async (processes: ProcessInfo[]) => {
    const reading = store.read("a", true);
    await settle();
    const call = waiting("list_processes");
    call.answer(found(processes));
    await reading;
    return call.args;
  };
  return { ...sessions, store, read, endProcess, openConfirm, state: () => store.stateOf("a") };
}

beforeEach(() => {
  pending = [];
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command, args = {}) => {
    if (command === "connect_server") {
      logins += 1;
      return Promise.resolve({ serverId: args.serverId, connectedAt: `login ${String(logins)}`, capabilities });
    }
    if (["disconnect_server", "cancel_operation"].includes(command)) return Promise.resolve(undefined);
    return new Promise((resolve, reject) => { pending.push({ command, args, answer: resolve, fail: reject }); });
  });
});

describe("the list of processes", () => {
  it("asks the server to read twice only when there is nothing to compare with", async () => {
    const { read } = await setup();
    const began = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(began);
    expect((await read([process(5)])).twice).toBe(true);
    // Сразу после чтения сравнивать рано, а через минуту — поздно.
    clock.mockReturnValue(began + 50);
    expect((await read([process(5)])).twice).toBe(true);
    clock.mockReturnValue(began + 5050);
    expect((await read([process(5)])).twice).toBe(false);
    clock.mockReturnValue(began + 65_000);
    expect((await read([process(5)])).twice).toBe(true);
    clock.mockRestore();
  });

  it("keeps what was read when the next reading fails", async () => {
    const { store, read, state } = await setup();
    await read([process(5)]);
    const reading = store.read("a", true);
    await settle();
    waiting("list_processes").fail({ kind: "message", message: "broken" });
    await reading;
    expect(state().rows).toHaveLength(1);
    expect(state().error).toEqual({ kind: "message", message: "broken" });
  });

  it("belongs to one server and one session", async () => {
    const { store, read, state, closeSession, openSession } = await setup();
    await read([process(5)]);
    expect(store.stateOf("b").rows).toEqual([]);
    const late = store.read("a", true);
    await settle();
    const call = waiting("list_processes");
    await closeSession("a");
    await openSession("a");
    call.answer(found([process(6)]));
    await late;
    expect(state().rows).toEqual([]);
  });
});

describe("the chosen process", () => {
  it("stays chosen by its start, not by its number", async () => {
    const { store, read, state } = await setup();
    await read([process(5), process(6)]);
    void store.select("a", "5:100");
    await settle();
    waiting("read_process").answer({ command: "p5 --all", folder: null, program: null, unit: null, container: null });
    await settle();
    await read([process(6), process(5, { cpuTicks: 7 })]);
    expect(state().selection).toMatchObject({ ended: false, row: { pid: 5, cpuTicks: 7 }, details: { command: "p5 --all" } });
    await read([process(5, { startedTicks: 900, name: "other" })]);
    expect(state().selection).toMatchObject({ ended: true, row: { name: "p5" } });
  });

  it("gets its details later when leaving the page broke the reading", async () => {
    const { store, read, state } = await setup();
    await read([process(5)]);
    void store.select("a", "5:100");
    await settle();
    // Пока чтение идёт, список его не повторяет.
    await read([process(5)]);
    expect(pending.filter(({ command }) => command === "read_process")).toHaveLength(1);
    store.leave("a");
    waiting("read_process").fail({ kind: "cancelled", message: "Operation cancelled" });
    await settle();
    expect(state().selection).toMatchObject({ details: null, error: null });
    await read([process(5)]);
    await settle();
    waiting("read_process").answer({ command: "p5", folder: null, program: null, unit: null, container: null });
    await settle();
    expect(state().selection?.details?.command).toBe("p5");
  });

  it("does not get the details of the one chosen before", async () => {
    const { store, read, state } = await setup();
    await read([process(5), process(6)]);
    void store.select("a", "5:100");
    await settle();
    const first = waiting("read_process");
    void store.select("a", "6:100");
    await settle();
    first.answer({ command: "p5", folder: null, program: null, unit: null, container: null });
    await settle();
    expect(state().selection).toMatchObject({ row: { pid: 6 }, details: null });
    waiting("read_process").fail({ kind: "processFailed", reason: "gone", detail: "" });
    await settle();
    expect(state().selection?.ended).toBe(true);
  });
});

describe("ending a process", () => {
  /** Выбирает процесс, соглашается на вопрос и отвечает за сервер. */
  async function end(change: Partial<ProcessInfo>, settleSignal: (call: Call) => void) {
    const page = await setup();
    await page.read([process(5, change)]);
    const [row] = page.state().rows;
    if (!row) throw new Error("no process");
    const ending = page.endProcess("a", { row, details: null }, false);
    await settle();
    const question = page.openConfirm.value;
    question?.answer(true);
    await settle();
    const call = waiting("signal_process");
    expect(page.state().acting.has(row.key)).toBe(true);
    settleSignal(call);
    await settle();
    waiting("list_processes").answer(found([]));
    await ending;
    return { ...page, question, args: call.args };
  }

  it("sends the start of the process and says that it is still running", async () => {
    const { args, state, question } = await end({}, (call) => { call.answer("running"); });
    expect(args).toMatchObject({ pid: 5, startedTicks: 100, force: false, accessLossAccepted: false });
    expect(question).toMatchObject({ danger: false });
    expect(state()).toMatchObject({ notice: { failed: true }, acting: new Set() });
  });

  it("warns about the way of the connection", async () => {
    const { args, question } = await end({ guardsAccess: true }, (call) => { call.answer("ended"); });
    expect(question?.danger).toBe(true);
    expect(args.accessLossAccepted).toBe(true);
  });

  it("does not claim an outcome when the connection is lost", async () => {
    const { state } = await end({}, (call) => { call.fail({ kind: "message", message: "socket closed" }); });
    expect(state().notice?.text).toHaveLength(2);
    expect(state().notice?.text[1]).toBe("socket closed");
  });

  it("sends nothing without consent", async () => {
    const { read, state, endProcess, openConfirm } = await setup();
    await read([process(5)]);
    const [row] = state().rows;
    if (!row) throw new Error("no process");
    const ending = endProcess("a", { row, details: null }, true);
    await settle();
    openConfirm.value?.answer(false);
    await ending;
    expect(pending).toEqual([]);
  });
});
