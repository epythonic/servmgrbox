/** Проверки хранилища проблем: чьи они, что скрыто, о чём сообщено и что остаётся после неудачного чтения. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { HiddenProblem, ProblemSignals } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", systemd: true, docker: false, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", root: true };

/** Ответ сервера: занятость `/var` и упавшие службы. */
function system(percent: number, ...names: string[]): ProblemSignals {
  return {
    part: "system", memory: { usedBytes: 1, freeBytes: 9, totalBytes: 10, percent: 10 }, load: 0, cores: 1, uptimeSeconds: 60, services: { status: "known", names },
    disks: [{ mount: "/var", otherMounts: [], source: "/dev/sda1", fileSystem: "ext4", kind: "disk", silent: false, inodes: null, space: { totalBytes: 100, usedBytes: percent, availableBytes: 100 - percent, reservedBytes: 0, percent } }],
  };
}

/** Что ответит следующее чтение; ошибка бросается. */
let answer: () => Promise<unknown>;
let stored: HiddenProblem[] = [];
let logins = 0;

/** Чистые модули и подключённый сервер `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { useProblems } = await import("./store");
  await sessions.openSession("a");
  const store = useProblems();
  await store.load();
  /** Читает частые признаки с этим ответом. */
  const read = async (signals: ProblemSignals): Promise<void> => {
    answer = () => Promise.resolve(signals);
    await store.read("a", "system");
  };
  /** Ключи показанных проблем. */
  const shown = (): string[] => store.problemsOf("a").map(({ key }) => key);
  /** Проблема с этим ключом. */
  const problem = (key: string) => {
    const found = [...store.problemsOf("a"), ...store.hiddenOf("a")].find((item) => item.key === key);
    if (!found) throw new Error(`no problem ${key}`);
    return found;
  };
  return { sessions, store, read, shown, problem };
}

/** Записи о скрытом, отправленные в базу. */
const saved = (): unknown[] => tauri.invoke.mock.calls.filter(([command]) => command === "set_hidden_problem").map(([, args]) => args);

beforeEach(() => {
  stored = [];
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command, args) => {
    logins += 1;
    if (command === "connect_server") return Promise.resolve({ serverId: args?.serverId, connectedAt: `login ${logins}`, capabilities });
    if (command === "get_hidden_problems") return Promise.resolve(stored);
    if (command === "read_problem_signals") return answer();
    return Promise.resolve(null);
  });
});

describe("problems of a server", () => {
  it("are shown, counted and forgotten together with the session", async () => {
    const { sessions, store, read, shown } = await setup();
    await read(system(97, "nginx.service"));
    expect(shown()).toEqual(["service:nginx.service", "disk:/var"]);
    expect(store.levelOf("a")).toBe("critical");
    expect([...store.sectionsOf("a")]).toEqual([["services", "critical"], ["disk", "critical"]]);
    sessions.closeSession("a");
    expect(shown()).toEqual([]);
    expect(store.news).toEqual([]);
  });

  it("ignore an answer to a closed session", async () => {
    const { sessions, store, shown } = await setup();
    let late: (value: unknown) => void = () => undefined;
    answer = () => new Promise((resolve) => { late = resolve; });
    const reading = store.read("a", "system");
    await new Promise((resolve) => setTimeout(resolve, 0));
    sessions.closeSession("a");
    await sessions.openSession("a");
    late(system(97));
    await reading;
    expect(shown()).toEqual([]);
  });

  it("stay after a reading that failed", async () => {
    const { store, read, shown } = await setup();
    await read(system(97));
    const readAt = store.stateOf("a")?.system.readAt;
    answer = () => Promise.reject(new Error("timed out"));
    await store.read("a", "system");
    expect(shown()).toEqual(["disk:/var"]);
    expect(store.stateOf("a")?.system).toMatchObject({ failure: "timed out", readAt });
    await read(system(10));
    expect(store.stateOf("a")?.system).toMatchObject({ failure: null, problems: [] });
  });

  it("end the session when the login is rejected", async () => {
    const { sessions, store } = await setup();
    answer = () => Promise.reject(Object.assign(new Error("rejected"), { kind: "connectionFailed", step: "authentication", server: "a", host: "a", port: 22, detail: "", target: null }));
    await store.read("a", "system");
    expect(sessions.isConnected("a")).toBe(false);
    const asked = (): number => tauri.invoke.mock.calls.filter(([command]) => command === "read_problem_signals").length;
    const before = asked();
    await store.read("a", "system");
    expect(asked()).toBe(before);
  });
});

describe("hidden problems", () => {
  it("leave the count and the marks, and come back when asked", async () => {
    const { store, read, shown, problem } = await setup();
    await read(system(93));
    store.hide("a", problem("disk:/var"));
    expect([shown(), store.pressingOf("a"), store.levelOf("a")]).toEqual([[], [], null]);
    expect(store.hiddenOf("a")).toHaveLength(1);
    store.unhide("a", "disk:/var");
    expect(shown()).toEqual(["disk:/var"]);
    expect(saved()).toEqual([{ serverId: "a", problem: "disk:/var", level: "attention" }, { serverId: "a", problem: "disk:/var", level: null }]);
  });

  it("come back when they get worse", async () => {
    const { store, read, shown, problem } = await setup();
    await read(system(93));
    store.hide("a", problem("disk:/var"));
    await read(system(94));
    expect(shown()).toEqual([]);
    await read(system(97));
    expect(shown()).toEqual(["disk:/var"]);
    expect(store.news).toMatchObject([{ serverId: "a", keys: ["disk:/var"] }]);
    expect(saved().at(-1)).toEqual({ serverId: "a", problem: "disk:/var", level: null });
  });

  it("are new when they happen again", async () => {
    const { store, read, shown, problem } = await setup();
    await read(system(10, "nginx.service"));
    store.hide("a", problem("service:nginx.service"));
    await read(system(10));
    await read(system(10, "nginx.service"));
    expect(shown()).toEqual(["service:nginx.service"]);
  });

  it("survive a restart", async () => {
    stored = [{ serverId: "a", problem: "service:nginx.service", level: "critical" }, { serverId: "a", problem: "container:api", level: "attention" }];
    const { store, read, shown } = await setup();
    await read(system(10, "nginx.service"));
    expect(shown()).toEqual([]);
    expect(store.news).toEqual([]);
    // Контейнеры ещё не читали: о них ничего не известно, и запись остаётся.
    expect(saved()).toEqual([]);
  });
});

describe("news", () => {
  it("tell once about every new critical problem of a check", async () => {
    const { store, read } = await setup();
    await read(system(97, "a.service", "b.service"));
    expect(store.news).toMatchObject([{ serverId: "a", keys: ["disk:/var", "service:a.service", "service:b.service"] }]);
    store.dropNews("a");
    await read(system(97, "a.service", "b.service"));
    expect(store.news).toEqual([]);
    await read(system(97, "a.service", "b.service", "c.service"));
    expect(store.news).toMatchObject([{ keys: ["service:c.service"] }]);
    await read(system(97, "a.service", "b.service"));
    expect(store.news).toEqual([]);
  });

  it("are silent about what only needs attention", async () => {
    const { store, read } = await setup();
    await read(system(93));
    expect(store.news).toEqual([]);
  });
});
