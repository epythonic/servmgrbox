/** Проверки состояния обзора: серверы не смешиваются, сбой не стирает показанное, закрытый сеанс стирает всё. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ServerOverview } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, networkTool: "ss", journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };

/** Обзор сервера с этим именем хоста и памятью, занятой на столько процентов. */
function overview(serverId: string, memoryPercent: number): ServerOverview {
  return {
    serverId, collectedAt: "", hostname: `host-${serverId}`, os: "Debian", kernel: "6.1", architecture: "x86_64",
    cpu: { ticks: null, percent: 5, cores: 2, model: null },
    memory: { usedBytes: memoryPercent, freeBytes: 100 - memoryPercent, totalBytes: 100, percent: memoryPercent },
    swap: null, disks: [], uptimeSeconds: 60, loadAverages: [0.1, 0.1, 0.1], interfaces: [],
  };
}

/** Чтения обзора, на которые бэкенд ещё не ответил. */
let pending: { serverId: string; answer: (value: unknown) => void; fail: (error: unknown) => void }[] = [];
let connections = 0;

/** Хранилище с чистыми сеансами и очередью. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { useOverview } = await import("./store");
  const { operations } = await import("@/shared/api/operations");
  return { ...sessions, store: useOverview(), operations };
}

/** Отвечает на самое раннее чтение обзора сервера и ждёт, пока хранилище это заметит. */
async function answer(serverId: string, result: ServerOverview | { error: unknown }): Promise<void> {
  const index = pending.findIndex((read) => read.serverId === serverId);
  const [read] = pending.splice(index, 1);
  if ("error" in result) read?.fail(result.error);
  else read?.answer(result);
  await new Promise((resolve) => setTimeout(resolve, 0));
}

describe("overview store", () => {
  beforeEach(() => {
    pending = [];
    connections = 0;
    tauri.invoke.mockReset();
    tauri.invoke.mockImplementation((command, args) => {
      const serverId = typeof args?.serverId === "string" ? args.serverId : "";
      if (command === "connect_server") return Promise.resolve({ serverId, connectedAt: `connection-${(connections += 1)}`, capabilities });
      if (command === "get_overview") return new Promise((resolve, reject) => { pending.push({ serverId, answer: resolve, fail: reject }); });
      return Promise.resolve(null);
    });
  });

  it("keeps the overview of every server apart", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    await openSession("b");
    void store.read("a", true);
    void store.read("b", true);
    expect(store.stateOf("a")?.reading).toBe(true);
    // Ответы пришли в обратном порядке.
    await answer("b", overview("b", 70));
    await answer("a", overview("a", 20));
    expect(store.stateOf("a")?.overview?.hostname).toBe("host-a");
    expect(store.stateOf("b")?.overview?.hostname).toBe("host-b");
    expect(store.stateOf("a")?.history.map((sample) => sample.memory)).toEqual([20]);
    expect(store.stateOf("b")?.history.map((sample) => sample.memory)).toEqual([70]);
    expect(store.stateOf("a")).toMatchObject({ reading: false, error: null });
    expect(store.stateOf("a")?.readAt).toBeTypeOf("number");
    expect(store.stateOf("a")?.cpuPercent).toBe(5);
  });

  it("reads in the background in a slot of its server", async () => {
    const { store, openSession, operations } = await setup();
    await openSession("a");
    void store.read("a", true);
    expect(operations.value.active).toMatchObject([{ command: "get_overview", serverId: "a", slot: "overview:a", background: true }]);
    await answer("a", overview("a", 20));
    void store.read("a", false);
    expect(operations.value.active[0]?.background).toBeUndefined();
    await answer("a", overview("a", 20));
  });

  it("does not read a server that is not connected", async () => {
    const { store } = await setup();
    await store.read("a", true);
    expect(pending).toEqual([]);
    expect(store.stateOf("a")).toBeNull();
  });

  it("keeps what is shown when a reading fails and says why", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    void store.read("a", true);
    await answer("a", overview("a", 20));
    const shownAt = store.stateOf("a")?.readAt;
    const failure = { kind: "message", message: "Remote command timed out" };
    void store.read("a", true);
    await answer("a", { error: failure });
    const state = store.stateOf("a");
    expect(state?.overview?.hostname).toBe("host-a");
    expect(state?.readAt).toBe(shownAt);
    expect(state?.error).toBe(failure);
    expect(state?.reading).toBe(false);
    // На графике в этом месте разрыв.
    expect(state?.history.map((sample) => sample.memory)).toEqual([20, null]);
    // Удачное чтение снимает ошибку.
    void store.read("a", true);
    await answer("a", overview("a", 30));
    expect(store.stateOf("a")).toMatchObject({ error: null });
    expect(store.stateOf("a")?.history.map((sample) => sample.memory)).toEqual([20, null, 30]);
  });

  it("reports the failure of the first reading", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    void store.read("a", true);
    await answer("a", { error: "boom" });
    expect(store.stateOf("a")).toMatchObject({ overview: null, readAt: null, cpuPercent: null, error: "boom", reading: false, history: [] });
  });

  it("forgets everything when the session is closed and drops a late answer", async () => {
    const { store, openSession, closeSession } = await setup();
    await openSession("a");
    void store.read("a", true);
    await answer("a", overview("a", 20));
    void store.read("a", true);
    closeSession("a");
    expect(store.stateOf("a")).toBeNull();
    await answer("a", overview("a", 99));
    expect(store.stateOf("a")).toBeNull();
    // Новый сеанс начинает с пустой истории, и ответ прежнему сеансу к нему не относится.
    await openSession("a");
    void store.read("a", true);
    await answer("a", overview("a", 40));
    expect(store.stateOf("a")?.history.map((sample) => sample.memory)).toEqual([40]);
  });

  it("drops the answer of an earlier session that arrives during the next one", async () => {
    const { store, openSession, closeSession } = await setup();
    await openSession("a");
    void store.read("a", true);
    const [late] = pending.splice(0, 1);
    closeSession("a");
    await openSession("a");
    late?.answer(overview("a", 99));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(store.stateOf("a")?.overview ?? null).toBeNull();
  });

  it("closes the session when the login is rejected, so that it is not tried again every period", async () => {
    const { store, openSession, sessionOf } = await setup();
    await openSession("a");
    void store.read("a", true);
    await answer("a", overview("a", 20));
    const failure = { kind: "connectionFailed", step: "authentication", server: "a", host: "10.0.0.1", port: 22, detail: "denied", target: null, message: "rejected" };
    void store.read("a", true);
    await answer("a", { error: failure });
    expect(sessionOf("a")).toEqual({ state: "failed", failure });
    expect(store.stateOf("a")).toBeNull();
    await store.read("a", true);
    expect(pending).toEqual([]);
  });

  it("closes the session when the user does not trust the changed key", async () => {
    const { store, openSession, sessionOf } = await setup();
    const { setPrompts } = await import("@/shared/api/operations");
    let questions = 0;
    setPrompts({ unlock: () => Promise.resolve(), trustHostKey: () => Promise.resolve(false), replaceHostKey: () => { questions += 1; return Promise.resolve(false); } });
    await openSession("a");
    void store.read("a", true);
    await answer("a", { error: { kind: "hostKeyMismatch", host: "10.0.0.1", port: 22, keyType: "Ed25519", oldFingerprints: ["SHA256:OLD"], newFingerprint: "SHA256:NEW" } });
    expect(questions).toBe(1);
    expect(sessionOf("a")).toBeNull();
    await store.read("a", true);
    expect(pending).toEqual([]);
  });

  it("stops the reading nobody waits for and keeps what was shown", async () => {
    const { store, openSession, operations } = await setup();
    await openSession("a");
    void store.read("a", true);
    await answer("a", overview("a", 20));
    void store.read("a", true);
    const id = operations.value.active[0]?.id;
    store.stop("a");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(tauri.invoke).toHaveBeenCalledWith("cancel_operation", { operationId: id });
    expect(store.stateOf("a")).toMatchObject({ reading: false, error: null });
    expect(store.stateOf("a")?.history.length).toBe(1);
  });

  it("stays reading while a newer reading replaces an older one", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    void store.read("a", true);
    void store.read("a", false);
    await new Promise((resolve) => setTimeout(resolve, 0));
    // Прежнее чтение вытеснено: это не сбой, и читать не перестали.
    expect(store.stateOf("a")).toMatchObject({ reading: true, error: null });
    await answer("a", overview("a", 10));
    await answer("a", overview("a", 20));
    expect(store.stateOf("a")?.reading).toBe(false);
    expect(store.stateOf("a")?.history.length).toBe(1);
  });
});
