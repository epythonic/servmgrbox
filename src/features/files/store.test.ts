/** Проверки состояния экрана «Файлы»: серверы не смешиваются, опоздавший ответ отброшен, выбор переживает перечитывание. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FolderEntry, FolderPage } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, networkTool: "ss", journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };

/** Запись папки с этим путём. */
function entry(path: string): FolderEntry {
  const name = path.split("/").at(-1) ?? path;
  return { name, path, kind: "file", sizeBytes: 1, modifiedAt: 1, mode: 0o644, uid: 0, gid: 0, owner: "root", group: "root", hidden: name.startsWith("."), link: null };
}

/** Страница папки из этих путей. */
function page(paths: string[], extra: Partial<FolderPage> = {}): FolderPage {
  return { items: paths.map(entry), hasMore: false, total: paths.length, hiddenCount: 0, truncated: false, ...extra };
}

/** Чтения папок, на которые бэкенд ещё не ответил. */
let pending: { serverId: string; request: unknown; answer: (value: unknown) => void; fail: (error: unknown) => void }[] = [];
let connections = 0;

/** Хранилище с чистыми сеансами и очередью. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { useFiles } = await import("./store");
  const { operations } = await import("@/shared/api/operations");
  return { ...sessions, store: useFiles(), operations };
}

/** Отвечает на самое раннее чтение папки сервера и ждёт, пока хранилище это заметит. */
async function answer(serverId: string, result: FolderPage | { error: unknown }): Promise<unknown> {
  const index = pending.findIndex((read) => read.serverId === serverId);
  const [read] = pending.splice(index, 1);
  if ("error" in result) read?.fail(result.error);
  else read?.answer(result);
  await new Promise((resolve) => setTimeout(resolve, 0));
  return read?.request;
}

/** Имена показанных записей. */
function names(state: { entries: readonly FolderEntry[] }): string[] {
  return state.entries.map((item) => item.name);
}

describe("files store", () => {
  beforeEach(() => {
    pending = [];
    connections = 0;
    tauri.invoke.mockReset();
    tauri.invoke.mockImplementation((command, args) => {
      const serverId = typeof args?.serverId === "string" ? args.serverId : "";
      if (command === "connect_server") return Promise.resolve({ serverId, connectedAt: `connection-${(connections += 1)}`, capabilities });
      if (command === "list_remote_folder") return new Promise((resolve, reject) => { pending.push({ serverId, request: args?.request, answer: resolve, fail: reject }); });
      return Promise.resolve(null);
    });
  });

  it("keeps the folder, the order and the selection of every server apart", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    await openSession("b");
    void store.open("a", "/etc");
    void store.open("b", "/var/log");
    await answer("b", page(["/var/log/syslog"]));
    await answer("a", page(["/etc/hosts", "/etc/passwd"]));
    store.toggle("a", "/etc/hosts");
    void store.sortBy("b", "size");
    await answer("b", page(["/var/log/syslog"]));
    expect(store.stateOf("a")).toMatchObject({ path: "/etc", sort: "name", loaded: true, reading: false });
    expect(names(store.stateOf("a"))).toEqual(["hosts", "passwd"]);
    expect([...store.stateOf("a").selected]).toEqual(["/etc/hosts"]);
    expect(store.stateOf("b")).toMatchObject({ path: "/var/log", sort: "size", descending: false });
    expect(store.stateOf("b").selected.size).toBe(0);
  });

  it("shows hidden entries when a hidden one is what the folder was opened for", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    store.prepare("a", "/etc", "nginx");
    expect(store.stateOf("a").showHidden).toBe(false);
    store.prepare("a", "/root", ".ssh");
    expect(store.stateOf("a")).toMatchObject({ path: "/root", showHidden: true });
    store.prepare("a", "/etc");
    expect(store.stateOf("a").showHidden).toBe(true);
  });

  it("asks the backend for the order, the search and the hidden entries of the whole folder", async () => {
    const { store, openSession, operations } = await setup();
    await openSession("a");
    void store.open("a", "/srv");
    expect(operations.value.active).toMatchObject([{ command: "list_remote_folder", serverId: "a", slot: "files:a", subject: "/srv" }]);
    expect(operations.value.active[0]?.background).toBeUndefined();
    expect(await answer("a", page([]))).toEqual({ path: "/srv", showHidden: false, sort: "name", descending: false, filter: "", offset: 0, limit: 200 });
    void store.sortBy("a", "modified");
    expect((await answer("a", page([])))).toMatchObject({ sort: "modified", descending: false });
    void store.sortBy("a", "modified");
    expect((await answer("a", page([])))).toMatchObject({ sort: "modified", descending: true });
    void store.setHidden("a", true);
    expect((await answer("a", page([])))).toMatchObject({ showHidden: true });
    void store.search("a", "conf");
    expect((await answer("a", page([], { hiddenCount: 3 })))).toMatchObject({ filter: "conf", offset: 0 });
    expect(store.stateOf("a")).toMatchObject({ filter: "conf", hiddenCount: 3, loaded: true });
    // Тот же поиск ещё раз сервер не тревожит.
    await store.search("a", "conf");
    expect(pending).toEqual([]);
  });

  it("drops the answer about a folder that is no longer shown", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    void store.open("a", "/etc");
    const [late] = pending.splice(0, 1);
    void store.open("a", "/var");
    late?.answer(page(["/etc/hosts"]));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(store.stateOf("a")).toMatchObject({ path: "/var", loaded: false, reading: true });
    expect(names(store.stateOf("a"))).toEqual([]);
    await answer("a", page(["/var/log"]));
    expect(names(store.stateOf("a"))).toEqual(["log"]);
    expect(store.stateOf("a").reading).toBe(false);
  });

  it("clears the search and the selection when another folder is opened", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    void store.open("a", "/etc");
    await answer("a", page(["/etc/hosts"]));
    void store.search("a", "ho");
    await answer("a", page(["/etc/hosts"]));
    store.toggle("a", "/etc/hosts");
    void store.open("a", "/");
    expect(store.stateOf("a")).toMatchObject({ path: "/", filter: "", loaded: false });
    expect(store.stateOf("a").selected.size).toBe(0);
    await answer("a", page(["/etc"]));
  });

  it("keeps the selection of entries that are still there after a reread", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    void store.open("a", "/srv");
    await answer("a", page(["/srv/a", "/srv/b", "/srv/c"]));
    store.selectAll("a", true);
    expect(store.stateOf("a").selected.size).toBe(3);
    store.toggle("a", "/srv/c");
    void store.read("a");
    // Пока идёт перечитывание, показанное остаётся на месте.
    expect(names(store.stateOf("a"))).toEqual(["a", "b", "c"]);
    await answer("a", page(["/srv/b", "/srv/c", "/srv/d"]));
    expect([...store.stateOf("a").selected]).toEqual(["/srv/b"]);
    store.selectAll("a", false);
    expect(store.stateOf("a").selected.size).toBe(0);
  });

  it("reads the next page after the shown one and rereads as many as were shown", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    void store.open("a", "/srv");
    const first = Array.from({ length: 200 }, (_, index) => `/srv/f${index}`);
    await answer("a", page(first, { hasMore: true, total: 250 }));
    void store.more("a");
    // Запись f199 сдвинулась на следующую страницу: второй раз она не показана.
    const request = await answer("a", page(["/srv/f199", "/srv/g1", "/srv/g2"], { total: 250 }));
    expect(request).toMatchObject({ offset: 200, limit: 200 });
    expect(store.stateOf("a").entries.length).toBe(202);
    expect(store.stateOf("a")).toMatchObject({ hasMore: false, total: 250 });
    void store.read("a");
    expect(await answer("a", page(first))).toMatchObject({ offset: 0, limit: 202 });
  });

  it("names the reason instead of an empty list when the folder cannot be read", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    void store.open("a", "/srv");
    await answer("a", page(["/srv/a"]));
    store.toggle("a", "/srv/a");
    const failure = { kind: "fileFailed", reason: "notFound", path: "/srv", detail: "" };
    void store.read("a");
    await answer("a", { error: failure });
    expect(store.stateOf("a")).toMatchObject({ path: "/srv", loaded: false, error: failure, reading: false, entries: [] });
    expect(store.stateOf("a").selected.size).toBe(0);
    // Удачное чтение снимает ошибку.
    void store.open("a", "/");
    await answer("a", page(["/srv"]));
    expect(store.stateOf("a")).toMatchObject({ error: null, loaded: true });
  });

  it("does not read a server that is not connected", async () => {
    const { store } = await setup();
    await store.open("a", "/etc");
    expect(pending).toEqual([]);
    expect(store.stateOf("a").path).toBe("/");
  });

  it("remembers the folder another section asked to show", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    store.prepare("a", "/var/lib/docker");
    expect(pending).toEqual([]);
    void store.read("a");
    expect((await answer("a", page([])))).toMatchObject({ path: "/var/lib/docker" });
  });

  it("forgets everything when the session is closed and drops a late answer", async () => {
    const { store, openSession, closeSession } = await setup();
    await openSession("a");
    void store.open("a", "/etc");
    await answer("a", page(["/etc/hosts"]));
    store.setNotice("a", { text: ["done"], failed: false });
    void store.read("a");
    closeSession("a");
    expect(store.stateOf("a")).toMatchObject({ path: "/", loaded: false, notice: null });
    await answer("a", page(["/etc/hosts"]));
    expect(store.stateOf("a").entries).toEqual([]);
    // Итог действия, пришедший после отключения, на экран не попадает.
    store.setNotice("a", { text: ["late"], failed: true });
    expect(store.stateOf("a").notice).toBeNull();
    await openSession("a");
    void store.read("a");
    expect((await answer("a", page([])))).toMatchObject({ path: "/" });
  });

  it("closes the session when the login is rejected", async () => {
    const { store, openSession, sessionOf } = await setup();
    await openSession("a");
    const failure = { kind: "connectionFailed", step: "authentication", server: "a", host: "10.0.0.1", port: 22, detail: "denied", target: null, message: "rejected" };
    void store.open("a", "/etc");
    await answer("a", { error: failure });
    expect(sessionOf("a")).toEqual({ state: "failed", failure });
    expect(store.stateOf("a").loaded).toBe(false);
  });

  it("closes the session when the user does not trust the changed key", async () => {
    const { store, openSession, sessionOf } = await setup();
    const { setPrompts } = await import("@/shared/api/operations");
    setPrompts({ unlock: () => Promise.resolve(), trustHostKey: () => Promise.resolve(false), replaceHostKey: () => Promise.resolve(false) });
    await openSession("a");
    void store.open("a", "/etc");
    await answer("a", { error: { kind: "hostKeyMismatch", host: "10.0.0.1", port: 22, keyType: "ssh-ed25519", oldFingerprints: ["old"], newFingerprint: "new" } });
    expect(sessionOf("a")).toBeNull();
  });

  it("rereads after an action only while the screen is shown", async () => {
    const { store, openSession } = await setup();
    await openSession("a");
    void store.enter("a");
    await answer("a", page(["/a"]));
    void store.refresh("a");
    expect(pending.length).toBe(1);
    await answer("a", page(["/a", "/b"]));
    store.leave("a");
    await store.refresh("a");
    expect(pending).toEqual([]);
    expect(names(store.stateOf("a"))).toEqual(["a", "b"]);
  });

  it("stops the reading when the screen is left", async () => {
    const { store, openSession, operations } = await setup();
    await openSession("a");
    void store.open("a", "/etc");
    expect(operations.value.active.length).toBe(1);
    store.stop("a");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(operations.value.active).toEqual([]);
    expect(store.stateOf("a").reading).toBe(false);
  });
});
