/**
 * Проверки хранилища экрана портов: когда спрашивается root, что остаётся после
 * неудачного чтения и чьи это данные.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Listener, SocketList, SocketOwners } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: false };

/** Команда, дошедшая до бэкенда и ждущая ответа теста. */
interface Call {
  command: string;
  serverId: unknown;
  answer: (value: unknown) => void;
  fail: (error: unknown) => void;
}
let pending: Call[] = [];
/** Счётчик входов: у каждого сеанса своё время подключения. */
let logins = 0;

/** Ответ сервера с открытыми портами TCP. */
function found(ports: number[], change: Partial<SocketList> = {}): SocketList {
  const none = { active: 0, opening: 0, closing: 0, addresses: 0 };
  const listeners = ports.map((port): Listener => ({
    protocol: "tcp", address: "0.0.0.0", port, scope: "all", alsoIpv4: false, socket: `s${String(port)}`, owner: { id: 0, name: "root" }, unit: null, container: null, total: none, peers: [],
  }));
  return { listeners, outgoing: [], outgoingTotal: none, programs: [], allPrograms: false, sshPort: 22, ...change };
}

/** Программа `sshd` на порту 22: остальные порты сервер не назвал. */
const read: SocketOwners = { status: "read", programs: [{ socket: "s22", name: "sshd", pids: [7], unit: null, container: null }] };
const rejected: SocketOwners = { status: "unknown", reason: "passwordRejected", detail: "" };

/** Даёт очереди и хранилищу обработать ответы. */
async function settle(): Promise<void> {
  for (let step = 0; step < 5; step += 1) await new Promise((resolve) => setTimeout(resolve, 0));
}

/** Ждущая ответа команда этого сервера. */
function waiting(command: string, serverId = "a"): Call {
  const index = pending.findIndex((call) => call.command === command && call.serverId === serverId);
  const [call] = index < 0 ? [] : pending.splice(index, 1);
  if (!call) throw new Error(`${command} of ${serverId} was not called`);
  return call;
}

/** Сколько раз команда ушла на сервер. */
const sent = (command: string): number => tauri.invoke.mock.calls.filter(([name]) => name === command).length;

/** Чистые модули и подключённые серверы `a` и `b`; на экране порты сервера `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { useSockets } = await import("./store");
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  const store = useSockets();
  store.enter("a");
  /** Одно обновление по расписанию; root отвечает, только если его спросили. */
  const poll = async (list: SocketList, owners: SocketOwners = read) => {
    const polling = store.poll("a");
    await settle();
    waiting("read_sockets").answer(list);
    await settle();
    if (pending.some(({ command }) => command === "read_socket_owners")) waiting("read_socket_owners").answer(owners);
    await polling;
  };
  return { ...sessions, store, poll, state: () => store.stateOf("a") };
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
    return new Promise((resolve, reject) => { pending.push({ command, serverId: args.serverId, answer: resolve, fail: reject }); });
  });
});

describe("programs of the ports", () => {
  it("asks root once while the ports stay the same, and again about a new one", async () => {
    const { poll, state } = await setup();
    for (let round = 0; round < 3; round += 1) await poll(found([22, 80]));
    expect(sent("read_socket_owners")).toBe(1);
    expect(state().programs.get("s22")?.[0]?.name).toBe("sshd");
    // Порт закрылся: спрашивать не о чем.
    await poll(found([22]));
    expect(sent("read_socket_owners")).toBe(1);
    await poll(found([22, 443]));
    expect(sent("read_socket_owners")).toBe(2);
  });

  it("does not ask when the reader sees everything itself", async () => {
    const { store, poll } = await setup();
    await poll(found([22], { allPrograms: true }));
    await store.readPrograms("a");
    expect(sent("read_socket_owners")).toBe(0);
  });

  it("does not repeat a refused sudo until the user asks", async () => {
    const { store, poll, state } = await setup();
    await poll(found([22]), rejected);
    await poll(found([22, 80]));
    expect(sent("read_socket_owners")).toBe(1);
    expect(state()).toMatchObject({ denied: rejected, error: null });
    expect(state().list?.listeners).toHaveLength(2);
    const again = store.readPrograms("a");
    await settle();
    waiting("read_socket_owners").answer(read);
    await again;
    expect(state()).toMatchObject({ denied: null, readingPrograms: false });
    expect(state().programs.size).toBe(1);
  });

  it("does not repeat a failed reading by itself and keeps what was read", async () => {
    const { store, poll, state } = await setup();
    await poll(found([22]));
    const polling = store.poll("a");
    await settle();
    waiting("read_sockets").answer(found([22, 80]));
    await settle();
    waiting("read_socket_owners").fail({ kind: "message", message: "broken" });
    await polling;
    expect(state()).toMatchObject({ programsError: { kind: "message", message: "broken" }, readingPrograms: false });
    expect(state().programs.size).toBe(1);
    await poll(found([22, 80, 81]));
    expect(sent("read_socket_owners")).toBe(2);
  });
});

describe("a refresh asked for by the user", () => {
  it("reads everything again even when a reading by schedule is under way", async () => {
    const { store, poll, state } = await setup();
    await poll(found([22]));
    void store.poll("a");
    await settle();
    const refreshing = store.refresh("a");
    await settle();
    waiting("read_sockets").answer(found([]));
    await settle();
    waiting("read_sockets").answer(found([22]));
    await settle();
    waiting("read_socket_owners").answer(read);
    await refreshing;
    expect(state()).toMatchObject({ error: null, reading: false, readingPrograms: false });
    expect(state().list?.listeners).toHaveLength(1);
    expect(sent("read_socket_owners")).toBe(2);
  });

  it("is not pushed out by the schedule", async () => {
    const { store, poll, state } = await setup();
    await poll(found([22]));
    const refreshing = store.refresh("a");
    await settle();
    await store.poll("a");
    expect(sent("read_sockets")).toBe(2);
    waiting("read_sockets").answer(found([22, 80]));
    await settle();
    waiting("read_socket_owners").answer(read);
    await refreshing;
    expect(state().list?.listeners).toHaveLength(2);
  });
});

describe("the list of ports", () => {
  it("keeps what was read when the next reading fails", async () => {
    const { store, poll, state } = await setup();
    await poll(found([22]));
    const readAt = state().readAt;
    const polling = store.poll("a");
    await settle();
    waiting("read_sockets").fail({ kind: "message", message: "timed out" });
    await polling;
    expect(state()).toMatchObject({ readAt, error: { kind: "message", message: "timed out" }, reading: false });
    expect(state().list?.listeners).toHaveLength(1);
  });

  it("keeps the search, the tab and the choice through a refresh and apart from other servers", async () => {
    const { store, poll, state } = await setup();
    await poll(found([22, 80]));
    store.search("a", "ssh");
    store.show("a", { wideOnly: true });
    store.select("a", "tcp/80/0.0.0.0");
    await poll(found([22]));
    // Порт закрылся, но выбор помнится: экран скажет, что его больше нет.
    expect(state()).toMatchObject({ queries: { ports: "ssh", outgoing: "" }, wideOnly: true, selected: "tcp/80/0.0.0.0" });
    expect(store.stateOf("b")).toMatchObject({ list: null, queries: { ports: "", outgoing: "" }, wideOnly: false, selected: null });
    store.show("a", { tab: "outgoing" });
    store.search("a", "443");
    expect(state().queries).toEqual({ ports: "ssh", outgoing: "443" });
  });

  it("drops a late answer of a closed session and forgets the server", async () => {
    const { store, poll, state, closeSession } = await setup();
    await poll(found([22]));
    void store.poll("a");
    await settle();
    const late = waiting("read_sockets");
    await closeSession("a");
    late.answer(found([22, 80]));
    await settle();
    expect(state()).toMatchObject({ list: null, readAt: null, programsAt: null });
    expect(state().asked.size).toBe(0);
  });

  it("drops the reading when the screen leaves, without calling it a failure", async () => {
    const { store, state } = await setup();
    const polling = store.poll("a");
    await settle();
    store.leave("a");
    await polling;
    expect(state()).toMatchObject({ list: null, error: null, reading: false });
    expect(sent("read_socket_owners")).toBe(0);
  });

  it("closes the session when the login is rejected, so that it is not repeated every period", async () => {
    const { store, state, sessionOf } = await setup();
    const polling = store.poll("a");
    await settle();
    waiting("read_sockets").fail({ kind: "connectionFailed", step: "authentication", server: "a", host: "h", port: 22, detail: "", target: null, message: "" });
    await polling;
    expect(sessionOf("a")?.state).toBe("failed");
    expect(state()).toMatchObject({ list: null, error: null });
    await store.poll("a");
    expect(sent("read_sockets")).toBe(1);
  });
});
