/**
 * Проверки хранилища туннелей и действий: событие может обогнать ответ, падение
 * вне экрана не проходит молча, порт не открывается другим без согласия.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { TunnelConfig, TunnelFailure, TunnelInput, TunnelReport, TunnelState } from "@/shared/api/models";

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

const base: TunnelConfig = { id: "t1", serverId: "a", name: "Base", kind: "local", bindHost: "localhost", bindPort: 5432, targetHost: "db", targetPort: 5432 };
const lost: TunnelFailure = { reason: "lost", field: null, target: "", detail: "", connection: null };
const running: TunnelState = { status: "running", since: 0, connections: 0, listens: null, narrowed: false, lastRefusal: null };

/** Состояние туннеля `t1` с номером. */
function report(revision: number, state: TunnelState): TunnelReport {
  return { id: "t1", serverId: "a", revision, state };
}

/** Имена команд, ушедших в бэкенд. */
const sent = (): string[] => tauri.invoke.mock.calls.map(([command]) => command);

/** Чистые модули и прочитанный список сервера `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const { setLanguage } = await import("@/shared/i18n");
  setLanguage("en");
  const { useTunnels } = await import("./store");
  const actions = await import("./actions");
  const { openConfirm } = await import("@/shared/ui/confirm");
  const { operations } = await import("@/shared/api/operations");
  const sessions = await import("@/shared/api/sessions");
  const store = useTunnels();
  await store.watch();
  await store.load("a");
  /** Событие бэкенда. */
  const emit = (value: TunnelReport): void => { tauri.handlers.get("tunnel-changed")?.({ payload: value }); };
  return { store, actions, openConfirm, operations, sessions, emit };
}

let saved: TunnelConfig[] = [];
beforeEach(() => {
  saved = [base];
  tauri.handlers.clear();
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command) => {
    if (command === "get_tunnels") return Promise.resolve(saved);
    if (command === "get_tunnel_states") return Promise.resolve([]);
    if (command === "connect_server") return Promise.resolve({ serverId: "a", connectedAt: "now", capabilities: {} });
    if (command === "save_tunnel") return Promise.resolve(base);
    if (command === "start_tunnel") return Promise.resolve(report(5, running));
    return Promise.resolve(undefined);
  });
});

describe("states", () => {
  it("does not let an older answer replace a newer event", async () => {
    const { store, emit } = await setup();
    expect(store.tunnelState("t1").status).toBe("stopped");
    emit(report(3, { status: "failed", failure: lost }));
    emit(report(2, running));
    expect(store.tunnelState("t1").status).toBe("failed");
    emit(report(4, running));
    expect(store.tunnelState("t1").status).toBe("running");
  });

  it("tells about a tunnel that stopped while its screen was away, once", async () => {
    const { store, operations, emit } = await setup();
    const messages = (): string[] => operations.value.results.flatMap((result) => ("message" in result ? [String(result.message)] : []));
    store.enter("a");
    emit(report(1, { status: "failed", failure: lost }));
    expect(messages()).toEqual([]);
    store.leave("a");
    emit(report(2, running));
    emit(report(3, { status: "failed", failure: lost }));
    emit(report(4, { status: "failed", failure: lost }));
    expect(messages()).toEqual(["The tunnel “Base” stopped. The connection to the server is lost."]);
  });

  it("names the tunnels a disconnect would stop", async () => {
    const { store, emit } = await setup();
    emit(report(1, { status: "reconnecting", failure: lost, retryAt: 0 }));
    expect(store.activeOf("a")).toEqual(["Base"]);
    expect(store.activeOf("b")).toEqual([]);
    emit(report(2, { status: "stopped" }));
    expect(store.activeOf("a")).toEqual([]);
  });

  it("keeps the list when a reading fails", async () => {
    const { store } = await setup();
    tauri.invoke.mockRejectedValue({ kind: "message", message: "database is locked" });
    await store.load("a");
    expect(store.stateOf("a").list).toEqual([base]);
    expect(store.stateOf("a").error).toMatchObject({ message: "database is locked" });
  });

  it("starts afresh after a disconnect but keeps the names of the tunnels", async () => {
    const { store, sessions } = await setup();
    await sessions.openSession("a");
    await store.load("a");
    store.show("a", { query: "db", selected: "t1", notice: { failed: true, text: ["old"] } });
    sessions.closeSession("a");
    expect(store.stateOf("a")).toMatchObject({ list: [base], query: "", selected: null, notice: null });
  });

  it("hands over the target of another section once", async () => {
    const { store } = await setup();
    store.propose("a", { host: "127.0.0.1", port: 80 });
    expect(store.takeProposal("b")).toBeNull();
    expect(store.takeProposal("a")).toEqual({ host: "127.0.0.1", port: 80 });
    expect(store.takeProposal("a")).toBeNull();
  });
});

describe("actions", () => {
  const input: TunnelInput = { ...base, id: null };

  it("asks before opening a port to other computers and saves nothing on a refusal", async () => {
    const { actions, openConfirm } = await setup();
    const saving = actions.save({ ...input, bindHost: "0.0.0.0" }, true);
    await vi.waitFor(() => { expect(openConfirm.value).not.toBeNull(); });
    expect(openConfirm.value?.danger).toBe(true);
    openConfirm.value?.answer(false);
    await expect(saving).resolves.toBe(false);
    expect(sent()).not.toContain("save_tunnel");
  });

  it("starts a saved tunnel only when asked or when it already works", async () => {
    const { store, actions, emit } = await setup();
    await expect(actions.save(input, false)).resolves.toBe(true);
    expect(sent()).not.toContain("start_tunnel");
    expect(store.stateOf("a").selected).toBe("t1");
    emit(report(1, running));
    await actions.save({ ...input, id: "t1" }, false);
    expect(sent()).toContain("start_tunnel");
  });

  it("leaves the refusal of the fields to the form", async () => {
    const { store, actions } = await setup();
    tauri.invoke.mockRejectedValue({ kind: "tunnelFailed", ...lost, reason: "badPort", field: "bindPort" });
    await expect(actions.save(input, true)).rejects.toMatchObject({ field: "bindPort" });
    expect(store.stateOf("a").notice).toBeNull();
  });

  it("deletes only after consent and forgets the tunnel", async () => {
    const { store, actions, openConfirm, emit } = await setup();
    emit(report(1, running));
    store.show("a", { selected: "t1" });
    const staying = actions.remove(base);
    await vi.waitFor(() => { expect(openConfirm.value).not.toBeNull(); });
    expect(openConfirm.value?.text.join()).toContain("working now");
    openConfirm.value?.answer(false);
    await staying;
    expect(sent()).not.toContain("delete_tunnel");
    const leaving = actions.remove(base);
    await vi.waitFor(() => { expect(openConfirm.value).not.toBeNull(); });
    saved = [];
    openConfirm.value?.answer(true);
    await leaving;
    expect(store.stateOf("a")).toMatchObject({ list: [], selected: null });
    expect(store.tunnelState("t1").status).toBe("stopped");
    expect(store.busy.size).toBe(0);
  });

  it("shows why a tunnel could not be stopped", async () => {
    const { store, actions } = await setup();
    tauri.invoke.mockRejectedValue({ kind: "message", message: "still busy" });
    await actions.stop(base);
    expect(store.stateOf("a").notice).toEqual({ failed: true, text: ["still busy"] });
    expect(store.busy.size).toBe(0);
  });
});
