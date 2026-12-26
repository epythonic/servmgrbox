/**
 * Проверки хранилищ «Обслуживания»: чьё это состояние, что значит пропавшая
 * связь, сколько раз приложение стучится к серверу и чем закончилась очистка.
 */
import { createPinia, setActivePinia } from "pinia";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CleanupSizes, PowerPlan, PowerState } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: true, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };
const startedAt = 1_800_000_000_000;
const plan: PowerPlan = { kind: "reboot", word: "reboot", atMicros: 1_000_600_000_000, message: "" };
const lost = { kind: "connectionFailed", step: "refused", server: "a", host: "a", port: 22, detail: "", target: null, message: "refused" };
const rejected = { ...lost, step: "authentication", message: "rejected" };
/** Сервер на время не принимает соединений с этого компьютера. */
const penalized = { ...lost, step: "penalized", message: "closes connections" };
const sizes: CleanupSizes = { gap: null, journalBytes: 900, manager: "apt", packagesBytes: 50, containers: { program: "docker", images: 2, buildCache: "5MB" }, containersClosed: false, containersDetail: "" };

/** Состояние сервера с этими отличиями. */
function power(change: Partial<PowerState> = {}): PowerState {
  return {
    serverTime: 1_000_000, boot: { bootId: "one", initStarted: "5" }, keepsTime: true, plan: { state: "nothing" }, loginClosed: false,
    people: [], holders: [], work: { status: "idle" }, interrupted: false, accessUnit: "ssh.service", autostart: "yes", reboot: { state: "unknown", running: "" }, ...change,
  };
}

/** Команда, дошедшая до бэкенда и ждущая ответа теста. */
interface Call {
  command: string;
  args: Record<string, unknown>;
  answer: (value: unknown) => void;
  fail: (error: unknown) => void;
}
let pending: Call[] = [];
let logins = 0;

/** Даёт очереди и хранилищу обработать ответы, не двигая часы. */
async function settle(): Promise<void> {
  await vi.advanceTimersByTimeAsync(0);
}

/** Ждущая ответа команда этого сервера. */
function waiting(command: string, serverId = "a"): Call {
  const index = pending.findIndex((call) => call.command === command && call.args.serverId === serverId);
  const [call] = index < 0 ? [] : pending.splice(index, 1);
  if (!call) throw new Error(`${command} of ${serverId} was not called`);
  return call;
}

/** Сколько раз команда ушла на сервер. */
const sent = (command: string): number => tauri.invoke.mock.calls.filter(([name]) => name === command).length;

/** Чистые модули и подключённые серверы `a` и `b`; у `a` прочитано состояние. */
async function setup(first = power()) {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { operations } = await import("@/shared/api/operations");
  const { usePower } = await import("./store");
  const { useCleanup } = await import("./cleanup-store");
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  const store = usePower();
  const cleanup = useCleanup();
  /** Отвечает на следующее чтение состояния. */
  const read = async (answer: (call: Call) => void) => {
    const reading = store.read("a", true);
    await settle();
    answer(waiting("get_power_state"));
    await reading;
  };
  /** Начинает перезагрузку сразу; сервер отвечает, что начал. */
  const leave = async (kind: "reboot" | "powerOff" = "reboot") => {
    const changing = store.change("a", { kind, minutes: null, accessLossAccepted: false });
    await settle();
    waiting("change_power").answer({ outcome: "started" });
    await changing;
  };
  await read((call) => { call.answer(first); });
  return { ...sessions, operations, store, cleanup, read, leave, view: () => store.viewOf("a") };
}

beforeEach(() => {
  vi.useFakeTimers({ now: startedAt });
  pending = [];
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command, args = {}) => {
    if (command === "connect_server") {
      logins += 1;
      return Promise.resolve({ serverId: args.serverId, connectedAt: `login ${String(logins)}`, capabilities });
    }
    if (["disconnect_server", "cancel_operation"].includes(command)) return Promise.resolve(undefined);
    return new Promise((answer, fail) => { pending.push({ command, args, answer, fail }); });
  });
});
afterEach(() => { vi.useRealTimers(); });

describe("a reboot", () => {
  it("is over only when another boot answers", async () => {
    const { leave, view } = await setup();
    await leave();
    expect(view().departure).toMatchObject({ kind: "reboot", phase: "waiting" });
    expect(sent("probe_boot")).toBe(0);
    await vi.advanceTimersByTimeAsync(5_000);
    waiting("probe_boot").answer({ bootId: "one", initStarted: "5" });
    await vi.advanceTimersByTimeAsync(5_000);
    waiting("probe_boot").fail(lost);
    await vi.advanceTimersByTimeAsync(5_000);
    expect(view().departure?.phase).toBe("waiting");
    waiting("probe_boot").answer({ bootId: "two", initStarted: "5" });
    await settle();
    expect(view().departure).toBeNull();
    expect(view().notice?.failed).toBe(false);
    waiting("get_power_state").answer(power({ boot: { bootId: "two", initStarted: "5" } }));
    await vi.advanceTimersByTimeAsync(60_000);
    expect(sent("probe_boot")).toBe(3);
  });

  it("knocks no more than three times on a closed door", async () => {
    const { leave, view, sessionOf } = await setup();
    await leave();
    await vi.advanceTimersByTimeAsync(5_000);
    waiting("probe_boot").fail(rejected);
    await vi.advanceTimersByTimeAsync(19_000);
    expect(sent("probe_boot")).toBe(1);
    await vi.advanceTimersByTimeAsync(1_000);
    waiting("probe_boot").fail(rejected);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(view().departure?.phase).toBe("waiting");
    waiting("probe_boot").fail(rejected);
    await vi.advanceTimersByTimeAsync(120_000);
    expect(sent("probe_boot")).toBe(3);
    expect(sessionOf("a")).toMatchObject({ state: "failed" });
  });

  it("is waited for while it refuses this computer for a time", async () => {
    const { leave, view, sessionOf, store } = await setup();
    await leave();
    await vi.advanceTimersByTimeAsync(5_000);
    waiting("probe_boot").fail(rejected);
    // Пауза после отклонённого входа не отказ во входе: она пройдёт сама.
    for (let turn = 0; turn < 4; turn += 1) {
      await vi.advanceTimersByTimeAsync(20_000);
      waiting("probe_boot").fail(penalized);
      await settle();
    }
    expect(sessionOf("a")?.state).toBe("connected");
    expect(view().departure?.phase).toBe("waiting");
    store.stopWaiting("a");
    const checking = store.check("a");
    await settle();
    waiting("probe_boot").fail(penalized);
    await checking;
    expect(sessionOf("a")?.state).toBe("connected");
    expect(view().departure).toMatchObject({ phase: "stopped", silence: penalized });
  });

  it("is not waited for forever, and the server is not called dead", async () => {
    const { leave, view, store } = await setup();
    await leave();
    for (let spent = 0; spent < 610_000; spent += 5_000) {
      await vi.advanceTimersByTimeAsync(5_000);
      if (pending.length) waiting("probe_boot").fail(lost);
    }
    await settle();
    expect(view().departure).toMatchObject({ phase: "late" });
    const before = sent("probe_boot");
    await vi.advanceTimersByTimeAsync(60_000);
    expect(sent("probe_boot")).toBe(before);
    store.waitForReturn("a");
    await vi.advanceTimersByTimeAsync(5_000);
    expect(sent("probe_boot")).toBe(before + 1);
  });

  it("stops being waited for when the user says so, and is checked by hand", async () => {
    const { leave, view, store, read } = await setup();
    await leave();
    store.stopWaiting("a");
    await vi.advanceTimersByTimeAsync(60_000);
    expect(sent("probe_boot")).toBe(0);
    // Ушедший сервер по расписанию не читается.
    await expect(read(() => undefined)).rejects.toThrow("was not called");
    const checking = store.check("a");
    await settle();
    waiting("probe_boot").fail(lost);
    await checking;
    expect(view().departure).toMatchObject({ phase: "stopped", checking: false, silence: lost });
  });

  it("that never began can be left, but only after the server says so", async () => {
    const { leave, view, store } = await setup();
    await leave();
    store.stopWaiting("a");
    store.comeBack("a");
    expect(view().departure).toMatchObject({ phase: "stopped", same: false });
    const checking = store.check("a");
    await settle();
    waiting("probe_boot").answer({ bootId: "one", initStarted: "5" });
    await checking;
    expect(view().departure).toMatchObject({ same: true });
    store.comeBack("a");
    await settle();
    waiting("get_power_state").answer(power());
    await settle();
    expect(view()).toMatchObject({ departure: null, notice: null, error: null });
  });

  it("keeps to its own server and dies with its session", async () => {
    const { leave, view, store, closeSession } = await setup();
    await leave();
    expect(store.viewOf("b").departure).toBeNull();
    closeSession("a");
    await vi.advanceTimersByTimeAsync(60_000);
    expect(sent("probe_boot")).toBe(0);
    expect(view().power).toBeNull();
  });
});

describe("a shutdown", () => {
  it("is not waited for", async () => {
    const { leave, view } = await setup();
    await leave("powerOff");
    await vi.advanceTimersByTimeAsync(60_000);
    expect(view().departure).toMatchObject({ kind: "powerOff", phase: "off" });
    expect(sent("probe_boot")).toBe(0);
  });
});

describe("the check of the access", () => {
  it("that was cancelled can be asked again", async () => {
    const { store, view, operations } = await setup();
    const { cancelOperation } = await import("@/shared/api/operations");
    const checking = store.readForecast("a");
    await settle();
    const running = operations.value.active.find(({ command }) => command === "check_access_after_reboot");
    cancelOperation(running?.id ?? "");
    await checking;
    expect(view().forecast).toEqual({ reading: false, value: null, error: null });
  });

  it("answers only for the last question", async () => {
    const { store, view } = await setup();
    const first = store.readForecast("a");
    await settle();
    const second = store.readForecast("a");
    await settle();
    await first;
    expect(view().forecast.reading).toBe(true);
    const calls = pending.filter(({ command }) => command === "check_access_after_reboot");
    calls.at(-1)?.answer({ config: { state: "valid" }, accessUnit: "ssh.service", autostart: "yes" });
    calls.slice(0, -1).forEach((call) => { call.fail({ kind: "cancelled", message: "Operation cancelled" }); });
    await second;
    expect(view().forecast.value?.autostart).toBe("yes");
  });
});

describe("a plan", () => {
  it("explains a connection lost at its time, but not before it", async () => {
    const { read, view } = await setup(power({ plan: { state: "planned", plan } }));
    await vi.advanceTimersByTimeAsync(599_000);
    await read((call) => { call.fail(lost); });
    expect(view()).toMatchObject({ departure: null, error: lost });
    await vi.advanceTimersByTimeAsync(2_000);
    await read((call) => { call.fail(lost); });
    expect(view()).toMatchObject({ departure: { kind: "reboot", phase: "waiting" }, error: null });
  });

  it("carried out between two reads is noticed by the new boot", async () => {
    const { read, view } = await setup(power({ plan: { state: "planned", plan } }));
    await read((call) => { call.answer(power({ boot: { bootId: "one", initStarted: "77" } })); });
    expect(view().notice).toMatchObject({ failed: false });
    expect(view().power?.boot.initStarted).toBe("77");
  });

  it("is cancelled as it was shown, and a refusal is told", async () => {
    const { store, view } = await setup(power({ plan: { state: "planned", plan } }));
    const cancelling = store.cancelPlan("a", plan);
    await settle();
    const call = waiting("cancel_power");
    expect(call.args.plan).toEqual(plan);
    call.fail({ kind: "powerFailed", reason: "changed", detail: "" });
    await settle();
    waiting("get_power_state").answer(power());
    await cancelling;
    expect(view().notice?.failed).toBe(true);
    expect(view().power?.plan.state).toBe("nothing");
  });
});

describe("a command", () => {
  it("does not go at once while the app works on the server", async () => {
    const { store, cleanup } = await setup();
    const cleaning = cleanup.clean("a", { kind: "packages" });
    await settle();
    await store.change("a", { kind: "reboot", minutes: null, accessLossAccepted: false });
    expect(sent("change_power")).toBe(0);
    const planning = store.change("a", { kind: "reboot", minutes: 10, accessLossAccepted: false });
    await settle();
    waiting("change_power").answer({ outcome: "planned", state: power({ plan: { state: "planned", plan } }) });
    await planning;
    expect(store.viewOf("a").power?.plan.state).toBe("planned");
    waiting("run_cleanup").answer({ outcome: "measured", beforeBytes: 5, afterBytes: 1 });
    await cleaning;
  });

  it("with a lost answer is not called done", async () => {
    const { store, view, operations } = await setup();
    const changing = store.change("a", { kind: "reboot", minutes: 10, accessLossAccepted: false });
    await settle();
    waiting("change_power").answer({ outcome: "unknown", detail: "broken pipe" });
    await settle();
    waiting("get_power_state").answer(power());
    await changing;
    expect(view().notice).toMatchObject({ failed: true });
    expect(view().notice?.text).toContain("broken pipe");
    expect(operations.value.results[0]).toMatchObject({ command: "change_power", outcome: "interrupted" });
    expect(sent("change_power")).toBe(1);
  });
});

describe("cleanups", () => {
  it("replace the size that was measured again", async () => {
    const { cleanup } = await setup();
    const reading = cleanup.read("a");
    await settle();
    waiting("get_cleanup_sizes").answer(sizes);
    await reading;
    const cleaning = cleanup.clean("a", { kind: "journal", keepMegabytes: 100 });
    await settle();
    await cleanup.clean("a", { kind: "packages" });
    expect(sent("run_cleanup")).toBe(1);
    waiting("run_cleanup").answer({ outcome: "measured", beforeBytes: 900, afterBytes: 100 });
    await cleaning;
    expect(cleanup.viewOf("a")).toMatchObject({ running: null, sizes: { journalBytes: 100, packagesBytes: 50 } });
    expect(sent("get_cleanup_sizes")).toBe(1);
  });

  it("of images read the sizes again, and a leftover problem is a failure", async () => {
    const { cleanup, operations } = await setup();
    const cleaning = cleanup.clean("a", { kind: "containers" });
    await settle();
    waiting("run_cleanup").answer({ outcome: "containers", imagesRemoved: 2, imagesFreed: "1MB", cacheFreed: null, problem: "no builder" });
    await settle();
    waiting("get_cleanup_sizes").answer(sizes);
    await cleaning;
    expect(operations.value.results.find(({ command }) => command === "run_cleanup")).toMatchObject({ outcome: "failed", judged: true });
  });

  it("that failed keep the sizes and tell why", async () => {
    const { cleanup, closeSession } = await setup();
    const cleaning = cleanup.clean("a", { kind: "packages" });
    await settle();
    const refusal = { kind: "cleanupFailed", reason: "busy", detail: "apt-get" };
    waiting("run_cleanup").fail(refusal);
    await cleaning;
    expect(cleanup.viewOf("a").results.get("packages")).toEqual({ error: refusal });
    closeSession("a");
    expect(cleanup.viewOf("a").results.size).toBe(0);
  });
});
