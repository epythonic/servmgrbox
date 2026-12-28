/** Проверки хранилища сообщений: что и в каком порядке записано, что бывает при сбое базы и при отключении. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ProblemSignals, ServerMessage } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", systemd: true, docker: false, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", root: true };
const address = { host: "192.0.2.1", port: 22, jumpHostId: null };

/** Ответ сервера с упавшими службами. */
const system = (...names: string[]): ProblemSignals => ({ part: "system", memory: null, load: 0, cores: 1, uptimeSeconds: 60, services: { status: "known", names }, disks: [] });
/** Подключиться не удалось на этом шаге. */
const failure = (step: string): unknown => ({ kind: "connectionFailed", step, serverId: "a", server: "a", host: "192.0.2.1", port: 22, detail: "", target: null, message: "no", login: null });

let answer: () => Promise<unknown>;
let database: ServerMessage[] = [];
let broken = false;
let logins = 0;

/** Чистые модули, подключённый сервер `a` и прочитанные сообщения. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { saveFailure } = await import("@/shared/lib/save-failure");
  const problems = (await import("./store")).useProblems();
  const messages = (await import("./message-store")).useMessages();
  await messages.load(() => address);
  await sessions.openSession("a");
  /** Чтение с этим ответом. */
  const read = async (next: () => Promise<unknown>, unattended = true): Promise<void> => {
    answer = next;
    await problems.read("a", "system", unattended);
  };
  /** Темы и исходы показанных сообщений. */
  const shown = (): string[] => messages.list.map(({ topic, outcome }) => `${topic} ${outcome}`);
  return { sessions, saveFailure, problems, messages, read, shown };
}

/** Ждёт, пока записи дойдут до базы. */
const settle = (): Promise<void> => new Promise((resolve) => { setTimeout(resolve, 0); });
/** Отправленные в базу команды о сообщениях. */
const commands = (): string[] => tauri.invoke.mock.calls.map(([command]) => command).filter((command) => command.endsWith("_server_message"));

/** Сообщение ли это из доводов команды. */
const isMessage = (value: unknown): value is ServerMessage => typeof value === "object" && value !== null && "id" in value && "topic" in value;

/** Подставная база: ведёт себя как бэкенд. */
function store(command: string, args?: Record<string, unknown>): Promise<null> {
  const message = args?.message;
  if (!isMessage(message)) return Promise.reject(new Error("no message"));
  if (broken) return Promise.reject(new Error("disk full"));
  if (command === "add_server_message") database.push(message);
  else database = database.map((item) => (item.id === message.id ? message : item));
  return Promise.resolve(null);
}

beforeEach(() => {
  database = [];
  broken = false;
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command, args) => {
    logins += 1;
    if (command === "connect_server") return Promise.resolve({ serverId: args?.serverId, connectedAt: `login ${logins}`, capabilities });
    if (command === "read_problem_signals") return answer();
    if (command === "get_server_messages") return Promise.resolve([...database]);
    if (command === "clear_server_messages") database = [];
    if (command === "add_server_message" || command === "change_server_message") return store(command, args);
    return Promise.resolve(null);
  });
});

describe("server messages", () => {
  it("are saved with the address and changed in place", async () => {
    const { read, shown } = await setup();
    await read(() => Promise.resolve(system("nginx.service")));
    await read(() => Promise.resolve(system()));
    await settle();
    expect(shown()).toEqual(["service:nginx.service ended"]);
    expect(commands()).toEqual(["add_server_message", "change_server_message"]);
    expect(tauri.invoke.mock.calls.find(([command]) => command === "add_server_message")?.[1]).toMatchObject({ address });
    expect(database).toMatchObject([{ outcome: "ended", seen: false }]);
  });

  it("are not written again while only the time of the check changes", async () => {
    const { read } = await setup();
    for (let time = 0; time < 5; time += 1) await read(() => Promise.resolve(system("nginx.service")));
    await settle();
    expect(commands()).toEqual(["add_server_message"]);
  });

  it("lose the future together with the session and after a restart", async () => {
    const first = await setup();
    await first.read(() => Promise.resolve(system("nginx.service")));
    first.sessions.closeSession("a");
    expect(first.shown()).toEqual(["service:nginx.service unknown"]);
    await settle();
    database = database.map((message) => ({ ...message, outcome: "going" }));
    const second = await setup();
    expect(second.shown()).toEqual(["service:nginx.service unknown"]);
    await settle();
    expect(database).toMatchObject([{ outcome: "unknown" }]);
  });

  it("tell about a rejected login, which closes the session", async () => {
    const { read, shown } = await setup();
    await read(() => Promise.resolve(system()));
    await read(() => Promise.reject(failure("authentication")));
    expect(shown()).toEqual(["connection unknown"]);
  });

  it("stop the checks of a server that needs a person and ask nothing", async () => {
    const { read, shown, messages, sessions } = await setup();
    await read(() => Promise.resolve(system()));
    await read(() => Promise.reject({ kind: "needsPerson", message: "no" }));
    expect(shown()).toEqual(["connection going"]);
    expect(messages.contacts.servers.get("a")?.waiting).toBe(true);
    expect(sessions.isConnected("a")).toBe(true);
    messages.onReturn();
    await read(() => Promise.resolve(system()), false);
    expect(shown()).toEqual(["connection ended"]);
  });

  it("are visible when the database is not, and the failure is told once", async () => {
    const { read, shown, saveFailure } = await setup();
    broken = true;
    await read(() => Promise.resolve(system("nginx.service")));
    await settle();
    expect(saveFailure.value).toBe("disk full");
    saveFailure.value = null;
    await read(() => Promise.resolve(system()));
    await settle();
    expect(saveFailure.value).toBeNull();
    expect(shown()).toEqual(["service:nginx.service ended"]);
    // База снова пишется: следующее изменение записывает сообщение целиком.
    broken = false;
    await read(() => Promise.resolve(system("nginx.service")));
    await settle();
    expect(database).toMatchObject([{ times: 2, outcome: "going" }]);
  });

  it("disappear when the backend has erased them with the address", async () => {
    const { read, messages, shown } = await setup();
    await read(() => Promise.resolve(system("nginx.service")));
    void settle();
    await messages.refresh();
    expect(shown()).toHaveLength(1);
    database = [];
    await messages.refresh();
    expect(shown()).toEqual([]);
  });

  it("are deleted all together", async () => {
    const { read, messages, shown } = await setup();
    await read(() => Promise.resolve(system("nginx.service")));
    messages.clear();
    await read(() => Promise.resolve(system("nginx.service")));
    await settle();
    expect(shown()).toEqual([]);
    expect(database).toEqual([]);
  });

  it("are read when the user hides the problem", async () => {
    const { read, problems, messages } = await setup();
    await read(() => Promise.resolve(system("nginx.service")));
    expect(messages.unseen).toHaveLength(1);
    const [problem] = problems.problemsOf("a");
    if (problem) problems.hide("a", problem);
    expect(messages.unseen).toHaveLength(0);
  });
});
