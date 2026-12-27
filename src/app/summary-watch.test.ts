/** Проверки сводок вместе с каркасом: что записано и с каким адресом, что остаётся после отключения и сбоя базы. */
import { createPinia, setActivePinia } from "pinia";
import { effectScope, nextTick, type EffectScope } from "vue";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ProblemSignals, SavedSummary, ServerProfile } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };

/** Сохранённый сервер. */
function profile(id: string, change: Partial<ServerProfile> = {}): ServerProfile {
  return { id, name: id, host: `${id}.example`, username: "root", port: 22, authMethod: "password", tags: [], notes: "", card: { responsible: "", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }, favorite: false, createdAt: "", updatedAt: "", ...change };
}

/** Ответ сервера: занятость `/var` и упавшие службы. */
function system(percent: number, ...names: string[]): ProblemSignals {
  return {
    part: "system", memory: null, load: 0.5, cores: 2, uptimeSeconds: 90_000, services: { status: "known", names },
    disks: [{ mount: "/var", otherMounts: [], source: "/dev/sda1", fileSystem: "ext4", kind: "disk", silent: false, inodes: null, space: { totalBytes: 100, usedBytes: percent, availableBytes: 100 - percent, reservedBytes: 0, percent } }],
  };
}

/** Что ответит следующее чтение и что лежит в базе. */
let answer: () => Promise<unknown>;
let stored: () => Promise<SavedSummary[]>;
let saving: () => Promise<unknown>;
let scope: EffectScope | undefined;

/** Даёт обещаниям и наблюдателям закончиться. */
async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
}

/** Чистые модули, два сервера в списке, подключён `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { useProblems } = await import("@/features/problems/store");
  const { useSummaries } = await import("@/features/problems/summaries");
  const { useServers } = await import("@/features/servers/store");
  const { useSummaryWatch } = await import("./summary-watch");
  const { saveFailure } = await import("@/shared/lib/save-failure");
  const servers = useServers();
  servers.put(profile("a", { port: 2222, jumpHostId: "b" }));
  servers.put(profile("b"));
  const [problems, summaries] = [useProblems(), useSummaries()];
  await summaries.load();
  scope = effectScope();
  scope.run(useSummaryWatch);
  await sessions.openSession("a");
  /** Читает частые признаки с этим ответом. */
  const read = async (signals: ProblemSignals): Promise<void> => {
    answer = () => Promise.resolve(signals);
    await problems.read("a", "system");
    await settle();
  };
  return { sessions, servers, problems, summaries, read, saveFailure };
}

/** Сводки, отправленные в базу. */
const saved = (): (Record<string, unknown> | undefined)[] => tauri.invoke.mock.calls.filter(([command]) => command === "save_server_summary").map(([, args]) => args);

beforeEach(() => {
  stored = () => Promise.resolve([]);
  saving = () => Promise.resolve(null);
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command, args) => {
    if (command === "connect_server") return Promise.resolve({ serverId: args?.serverId, connectedAt: "login", capabilities });
    if (command === "get_server_summaries") return stored();
    if (command === "save_server_summary") return saving();
    if (command === "read_problem_signals") return answer();
    return Promise.resolve(null);
  });
});

afterEach(() => {
  scope?.stop();
  scope = undefined;
});

describe("the summaries of servers", () => {
  it("are saved with the address they came from, once for every change", async () => {
    const { summaries, read } = await setup();
    await read(system(96, "nginx.service"));
    expect(saved()).toMatchObject([{ serverId: "a", address: { host: "a.example", port: 2222, jumpHostId: "b" }, summary: { disk: { mount: "/var", percent: 96 }, memoryPercent: null, problems: 2, level: "critical" } }]);
    expect(summaries.shownOf("a")).toMatchObject({ fresh: true, live: true, uptimeSeconds: 90_000, marks: { disk: "critical" } });
    expect(summaries.shownOf("b")).toBeNull();
  });

  it("stay as the past after a disconnect, without the uptime and the marks", async () => {
    const { sessions, summaries, read } = await setup();
    await read(system(96));
    sessions.closeSession("a");
    await settle();
    expect(summaries.shownOf("a")).toMatchObject({ fresh: false, live: false, uptimeSeconds: null, marks: { disk: null }, summary: { disk: { percent: 96 }, problems: 1 } });
  });

  it("survive a restart until the server is read again", async () => {
    stored = () => Promise.resolve([{ serverId: "a", summary: { readAt: 5, memoryPercent: 12, disk: null, load: null, cores: null, problems: 0, level: null } }]);
    const { summaries, read } = await setup();
    expect(summaries.shownOf("a")).toMatchObject({ live: false, summary: { readAt: 5, memoryPercent: 12 } });
    await read(system(50));
    expect(summaries.shownOf("a")).toMatchObject({ live: true, summary: { disk: { percent: 50 } } });
  });

  it("do not count a hidden problem, not even in the past", async () => {
    const { sessions, problems, summaries, read } = await setup();
    await read(system(96));
    const [problem] = problems.problemsOf("a");
    if (!problem) throw new Error("no problem");
    problems.hide("a", problem);
    await settle();
    sessions.closeSession("a");
    await settle();
    expect(saved().at(-1)).toMatchObject({ summary: { problems: 0, level: null } });
    expect(summaries.shownOf("a")?.summary).toMatchObject({ problems: 0, level: null });
  });

  it("are not of now after a check that failed", async () => {
    const { problems, summaries, read } = await setup();
    await read(system(50));
    answer = () => Promise.reject(new Error("timed out"));
    await problems.read("a", "system");
    expect(summaries.shownOf("a")).toMatchObject({ fresh: false, live: true, summary: { disk: { percent: 50 } } });
    await read(system(51));
    expect(summaries.shownOf("a")).toMatchObject({ fresh: true, summary: { disk: { percent: 51 } } });
  });

  it("ignore an answer that came after the session of the old address", async () => {
    const { sessions, servers, problems, summaries } = await setup();
    let late: (value: unknown) => void = () => undefined;
    answer = () => new Promise((resolve) => { late = resolve; });
    const reading = problems.read("a", "system");
    await settle();
    servers.put(profile("a", { host: "other.example" }));
    sessions.closeSession("a");
    late(system(96));
    await reading;
    await settle();
    expect(saved()).toEqual([]);
    expect(summaries.shownOf("a")).toBeNull();
  });

  it("go on without the database and tell about it", async () => {
    stored = () => Promise.reject(new Error("the database is busy"));
    saving = () => Promise.reject(new Error("the disk is full"));
    const { summaries, read, saveFailure } = await setup();
    expect(saveFailure.value).toBe("the database is busy");
    await read(system(50));
    expect(saveFailure.value).toBe("the disk is full");
    await read(system(51));
    expect(summaries.shownOf("a")?.summary.disk?.percent).toBe(51);
  });
});
