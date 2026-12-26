/**
 * Проверки хранилища «Обновлений безопасности»: чьё это состояние, когда читаются
 * чужие процессы и чем закончилось изменение настройки.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AutoUpdates, OutdatedPrograms, SecurityState } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };
const off: AutoUpdates = { installed: true, switchedOn: false, problems: [{ kind: "switchedOff" }], lastRunAt: null, reboots: false, rebootTime: null, skippedSources: [], skippedPackages: [], onlyPackages: [] };
const on: AutoUpdates = { ...off, switchedOn: true, problems: [] };
const quiet: OutdatedPrograms = { complete: true, gap: null, programs: [] };

/** Состояние сервера, на котором ждёт это исправление. */
function state(name: string): SecurityState {
  return {
    manager: "apt", managerName: "apt",
    updates: { answer: "known", fixes: [{ name, from: "1", to: "2", held: false }], others: 0, listsUpdatedAt: 1, sourceChangedAt: 1, detail: "" },
    support: { release: "", ends: null, extendedEnds: null }, autoUpdates: off, reboot: { state: "unknown", running: "" }, now: 1,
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

/** Отвечает на команду и ждёт, пока ответ обработан. */
async function answer(command: string, value: unknown, serverId = "a"): Promise<void> {
  waiting(command, serverId).answer(value);
  await settle();
}

/** Сколько раз команда ушла на сервер. */
const sent = (command: string): number => tauri.invoke.mock.calls.filter(([name]) => name === command).length;

/** Чистые модули и подключённые серверы `a` и `b`; на экране сервер `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { operations } = await import("@/shared/api/operations");
  const { setLanguage } = await import("@/shared/i18n");
  const { useSecurity } = await import("./store");
  setLanguage("ru");
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  const store = useSecurity();
  store.enter("a");
  void store.read("a", true);
  await settle();
  await answer("get_security_state", state("libssl3"));
  await answer("get_outdated_programs", quiet);
  return { store, operations, ...sessions, view: () => store.viewOf("a"), notice: () => store.viewOf("a").notice?.text.join(" ") ?? "" };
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

describe("security store", () => {
  it("keeps every server apart and forgets a closed one", async () => {
    const { store, view, closeSession } = await setup();
    void store.read("b", true);
    await settle();
    await answer("get_security_state", state("curl"), "b");
    expect(view().state?.updates?.fixes[0]?.name).toBe("libssl3");
    expect(store.viewOf("b").state?.updates?.fixes[0]?.name).toBe("curl");
    void store.read("a", true);
    await settle();
    closeSession("a");
    await answer("get_security_state", state("late"));
    expect(view().state).toBeNull();
  });

  it("reads the processes of others when the screen is shown, not on schedule", async () => {
    const { store, view } = await setup();
    void store.read("a", true);
    await settle();
    await answer("get_security_state", state("libssl3"));
    expect(sent("get_outdated_programs")).toBe(1);
    store.leave("a");
    store.enter("a");
    await settle();
    expect(sent("get_outdated_programs")).toBe(2);
    expect(view().readingOutdated).toBe(true);
    const programs = [{ owner: { kind: "other" }, name: "crond", processes: 1, files: [] }];
    await answer("get_outdated_programs", { ...quiet, programs });
    expect(view().outdated?.programs).toHaveLength(1);
    expect(view().readingOutdated).toBe(false);
  });

  it("keeps what is shown when a later read fails", async () => {
    const { store, view } = await setup();
    const error = { kind: "message", message: "timed out" };
    void store.read("a", true);
    void store.readOutdated("a");
    await settle();
    waiting("get_security_state").fail(error);
    waiting("get_outdated_programs").fail(error);
    await settle();
    expect(view()).toMatchObject({ error, outdatedError: error, outdated: quiet, readingOutdated: false });
    expect(view().state).not.toBeNull();
  });

  it("does not repeat a rejected login", async () => {
    const { store, isConnected } = await setup();
    void store.read("a", true);
    await settle();
    waiting("get_security_state").fail({ kind: "connectionFailed", step: "authentication", server: "a", host: "a", port: 22, detail: "", target: null, message: "rejected" });
    await settle();
    expect(isConnected("a")).toBe(false);
  });

  it("sends a change once and shows the state that was read after it", async () => {
    const { store, view, notice } = await setup();
    void store.setAutoUpdates("a", true);
    void store.setAutoUpdates("a", true);
    await settle();
    expect(sent("set_auto_updates")).toBe(1);
    await answer("set_auto_updates", { status: "read", autoUpdates: on, overriddenBy: null });
    expect(view().state?.autoUpdates).toEqual(on);
    expect(notice()).toBe("Автоматические обновления включены.");
    // Состояние целиком перечитывается сразу, не дожидаясь расписания.
    expect(sent("get_security_state")).toBe(2);
    expect(view().acting).toBe(false);
  });

  it("counts a setting without effect as a failure in the list of operations too", async () => {
    const { store, operations, view } = await setup();
    void store.setAutoUpdates("a", true);
    await settle();
    await answer("set_auto_updates", { status: "read", autoUpdates: off, overriddenBy: "/etc/apt/apt.conf.d/99local" });
    expect(view().notice?.failed).toBe(true);
    expect(operations.value.results.find(({ command }) => command === "set_auto_updates")).toMatchObject({ outcome: "failed", judged: true });
  });

  it("tells a refusal in words and a cancelled change honestly", async () => {
    const { store, notice } = await setup();
    void store.setAutoUpdates("a", true);
    await settle();
    waiting("set_auto_updates").fail({ kind: "securityFailed", reason: "needsRoot", detail: "a is not in the sudoers file" });
    await settle();
    expect(notice()).toContain("только root");
    expect(notice()).toContain("sudoers");
    void store.setAutoUpdates("a", true);
    await settle();
    waiting("set_auto_updates").fail({ kind: "cancelled", message: "cancelled" });
    await settle();
    expect(notice()).toBe("Отменено, на сервере ничего не изменено.");
  });

  it("tells the outcome in the list of operations to those who left the screen", async () => {
    const { store, operations, view } = await setup();
    void store.setAutoUpdates("a", false);
    await settle();
    store.leave("a");
    await answer("set_auto_updates", { status: "read", autoUpdates: off, overriddenBy: null });
    expect(view().notice).toBeNull();
    expect(operations.value.results.some(({ message }) => message === "Автоматические обновления выключены.")).toBe(true);
    expect(sent("get_security_state")).toBe(1);
  });
});
