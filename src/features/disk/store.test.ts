/** Проверки хранилища дисков: чьи это данные, кто начинает измерение и что остаётся после отмены. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DiskEntry, DiskMeasurement, FileSystem, MeasureOutcome } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Alpine", packageManager: "apk", initSystem: "openrc", systemd: false, docker: true, podman: false, sudo: true, journalctl: false, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "BusyBox", root: false };

/** Команда, дошедшая до бэкенда и ждущая ответа теста. */
interface Call {
  command: string;
  args: Record<string, unknown>;
  answer: (value: unknown) => void;
  fail: (error: unknown) => void;
}
let pending: Call[] = [];
let logins = 0;

/** Файловая система с этими местами, занятая на 5 МБ. */
function system(mount: string, ...otherMounts: string[]): FileSystem {
  return { mount, otherMounts, source: `/dev/${mount}`, fileSystem: "ext4", kind: "disk", space: { totalBytes: 100, usedBytes: 5_000_000, availableBytes: 50, reservedBytes: 0, percent: 50 }, inodes: null, silent: false };
}

/** Удачное измерение папки с записями «путь, размер». */
function done(folder: string, ...entries: [string, number][]): MeasureOutcome {
  const measurement: DiskMeasurement = {
    folder, entries: entries.map(([path, bytes]): DiskEntry => ({ path, bytes, kind: "folder", modifiedAt: null, lengthBytes: null })),
    unnamed: [], walked: 1, unread: 0, cut: false, capped: false, whole: true, fileSystem: "ext4", usedBytes: null, held: [], gap: null,
  };
  return { status: "measured", measurement };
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

/** Чистые модули и подключённые серверы `a` и `b`; у `a` прочитаны диски. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { useDisk } = await import("./store");
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  const store = useDisk();
  /** Одно чтение дисков сервера `a`. */
  const read = async (systems: FileSystem[]) => {
    const reading = store.read("a", true);
    await settle();
    waiting("list_file_systems").answer(systems);
    await reading;
  };
  /** Одно измерение папки сервера `a` с этим ответом. */
  const measure = async (folder: string, outcome: MeasureOutcome) => {
    const measuring = store.measure("a", folder);
    await settle();
    const call = waiting("measure_folder");
    call.answer(outcome);
    await measuring;
    return call.args;
  };
  await read([system("/", "/var/lib/docker"), system("/data")]);
  return { ...sessions, store, read, measure, state: () => store.stateOf("a") };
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
    return new Promise((answer, fail) => { pending.push({ command, args, answer, fail }); });
  });
});

describe("the disks of a server", () => {
  it("are read without measuring anything", async () => {
    const { state } = await setup();
    expect(state()).toMatchObject({ place: "/", measuring: null, error: null });
    expect(tauri.invoke.mock.calls.map(([command]) => command)).not.toContain("measure_folder");
  });

  it("stay on the screen when a read fails", async () => {
    const { store, state } = await setup();
    const reading = store.read("a", true);
    await settle();
    waiting("list_file_systems").fail({ kind: "message", message: "no" });
    await reading;
    expect(state().systems).toHaveLength(2);
    expect(state().error).toEqual({ kind: "message", message: "no" });
  });

  it("give way to the system disk when the chosen one is gone", async () => {
    const { store, read, state } = await setup();
    store.choose("a", "/data");
    await read([system("/")]);
    expect(state()).toMatchObject({ place: "/", folder: "/" });
    // Место, где диск подключён ещё раз, — тоже его место.
    store.choose("a", "/");
    await read([system("/boot"), system("/")]);
    expect(state().place).toBe("/");
  });
});

describe("measuring", () => {
  it("tells the server how much to expect and keeps a result for every place", async () => {
    const { store, measure, state } = await setup();
    expect(await measure("/", done("/", ["/", 4_000_000], ["/var", 3_000_000]))).toMatchObject({ folder: "/", expectedBytes: 5_000_000 });
    expect(await measure("/var", done("/var", ["/var", 1_000_000]))).toMatchObject({ folder: "/var", expectedBytes: 3_000_000 });
    expect(state().measured.get("/")?.result.entries.map(({ path, bytes }) => [path, bytes])).toEqual([["/", 2_000_000], ["/var", 1_000_000]]);
    store.choose("a", "/data");
    await measure("/data", done("/data", ["/data", 1]));
    expect([...state().measured.keys()]).toEqual(["/", "/data"]);
    expect(state().folder).toBe("/data");
  });

  it("goes one at a time and keeps the former result after a cancel", async () => {
    const { store, measure, state } = await setup();
    await measure("/", done("/", ["/", 7]));
    const again = store.measure("a", "/");
    await settle();
    await store.measure("a", "/data");
    expect(pending.filter(({ command }) => command === "measure_folder")).toHaveLength(1);
    const { operationId } = state().measuring ?? {};
    store.cancel("a");
    expect(tauri.invoke).toHaveBeenCalledWith("cancel_operation", { operationId });
    waiting("measure_folder").fail({ kind: "cancelled", message: "cancelled" });
    await again;
    expect(state()).toMatchObject({ measuring: null, failure: null });
    expect(state().measured.get("/")?.result.entries[0]?.bytes).toBe(7);
  });

  it("names the folder that could not be measured", async () => {
    const { store, state } = await setup();
    const measuring = store.measure("a", "/");
    await settle();
    waiting("measure_folder").fail({ kind: "message", message: "lost" });
    await measuring;
    expect(state().failure).toEqual({ folder: "/", error: { kind: "message", message: "lost" } });
  });

  it("goes up when the open folder is gone from the server", async () => {
    const { store, measure, state } = await setup();
    await measure("/", done("/", ["/", 9], ["/srv", 8], ["/srv/old", 7], ["/srv/old/in", 6]));
    store.show("a", { folder: "/srv/old/in" });
    await measure("/srv/old", { status: "noFolder" });
    expect(state().folder).toBe("/srv");
    expect(state().notice?.text[0]).toContain("/srv/old");
    expect(state().measured.get("/")?.result.entries.map(({ path }) => path)).toEqual(["/", "/srv"]);
  });

  it("belongs to its server even when the user went to another one", async () => {
    const { store, state } = await setup();
    const measuring = store.measure("a", "/");
    await settle();
    store.leave("a");
    waiting("measure_folder").answer(done("/", ["/", 7]));
    await measuring;
    expect(state().measured.size).toBe(1);
    expect(store.stateOf("b").measured.size).toBe(0);
  });

  it("is forgotten with the session, and a late answer does not come back", async () => {
    const { store, closeSession, openSession, state } = await setup();
    const measuring = store.measure("a", "/");
    await settle();
    const late = waiting("measure_folder");
    closeSession("a");
    await openSession("a");
    late.answer(done("/", ["/", 7]));
    await measuring;
    expect(state()).toMatchObject({ systems: null, measuring: null });
    expect(state().measured.size).toBe(0);
  });
});

describe("the space of containers", () => {
  it("is read when asked and keeps the former answer after a failure", async () => {
    const { store, state } = await setup();
    const usage = { program: "docker", kinds: [] };
    const reading = store.readContainers("a");
    await settle();
    expect(state().containers.reading).toBe(true);
    waiting("get_container_disk_usage").answer(usage);
    await reading;
    const again = store.readContainers("a");
    await settle();
    waiting("get_container_disk_usage").fail({ kind: "message", message: "no" });
    await again;
    expect(state().containers).toMatchObject({ usage, reading: false, error: { message: "no" } });
  });
});
