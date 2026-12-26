/** Проверки передач экрана «Файлы»: назначение на момент начала, вопрос о замене и то, кому он задаётся. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FolderEntry } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
const local = vi.hoisted(() => ({
  pickFiles: vi.fn<() => Promise<string[] | null>>(),
  pickFolder: vi.fn<() => Promise<string | null>>(),
  pickSaveTarget: vi.fn<(name: string) => Promise<string | null>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));
vi.mock("@/shared/api/local-files", () => local);
// Разделитель локальных путей зависит от системы; тест проверяет его на одной.
vi.mock("@/shared/api/window", () => ({ platform: "linux" }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };
const done = { transferId: "t", direction: "upload", path: "", completedBytes: 1, totalBytes: 1, completedFiles: 1, totalFiles: 1, done: true };

/** Запись папки `/srv` с этим именем. */
function entry(name: string, kind: FolderEntry["kind"] = "file"): FolderEntry {
  return { name, path: `/srv/${name}`, kind, sizeBytes: 1, modifiedAt: 1, mode: 0o644, uid: 0, gid: 0, owner: "root", group: "root", hidden: false, link: null };
}

/** Что бэкенд ответит на передачу. */
let reply: (command: string, args: Record<string, unknown>) => unknown = () => done;
/** Незавершённые ответы бэкенда: тест отпускает их сам. */
let held: (() => void)[] = [];

/** Аргументы всех вызовов команды. */
function argsOf(command: string): Record<string, unknown>[] {
  return tauri.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args ?? {});
}

/** Отказ «такой файл на сервере уже есть», пока замену не разрешили. */
function taken(_command: string, args: Record<string, unknown>): unknown {
  if (args.overwrite !== true) throw { kind: "uploadConflict", message: "exists", paths: [`${String(args.remotePath)}/x`], count: 1 };
  return done;
}

/** Модули с чистыми сеансами и очередью; серверы `a` и `b` подключены, на экране папка `/srv` сервера `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const { openSession } = await import("@/shared/api/sessions");
  const { setLanguage } = await import("@/shared/i18n");
  const transfers = await import("./transfers");
  const { useFiles } = await import("./store");
  const confirm = await import("@/shared/ui/confirm");
  const { operations } = await import("@/shared/api/operations");
  setLanguage("ru");
  await openSession("a");
  await openSession("b");
  const store = useFiles();
  store.prepare("a", "/srv");
  await store.enter("a");
  return { ...transfers, store, ...confirm, operations };
}

/** Ждёт, пока очередь и хранилище обработают ответы. */
async function settle(): Promise<void> {
  for (let step = 0; step < 8; step += 1) await new Promise((resolve) => setTimeout(resolve, 0));
}

describe("file transfers", () => {
  beforeEach(() => {
    reply = () => done;
    held = [];
    for (const pick of Object.values(local)) pick.mockReset();
    tauri.invoke.mockReset();
    tauri.invoke.mockImplementation((command, args) => {
      const serverId = typeof args?.serverId === "string" ? args.serverId : "";
      if (command === "connect_server") return Promise.resolve({ serverId, connectedAt: "now", capabilities });
      if (command === "list_remote_folder") return Promise.resolve({ items: [], hasMore: false, total: 0, hiddenCount: 0, truncated: false, unnamed: 0 });
      try {
        return Promise.resolve(reply(command, args ?? {}));
      } catch (error) {
        return Promise.reject(error);
      }
    });
  });

  it("uploads to the folder that was open when the user started, not to the one open later", async () => {
    const { uploadPaths, store } = await setup();
    reply = () => new Promise((resolve) => { held.push(() => { resolve(done); }); });
    uploadPaths("a", "/srv", ["/local/one", "/local/two"]);
    await settle();
    await store.open("a", "/etc");
    held.shift()?.();
    await settle();
    held.shift()?.();
    await settle();
    expect(argsOf("upload_path").map((args) => [args.serverId, args.localPath, args.remotePath, args.overwrite])).toEqual([
      ["a", "/local/one", "/srv", false],
      ["a", "/local/two", "/srv", false],
    ]);
  });

  it("remembers the destination before the window that picks the files opens", async () => {
    const { chooseAndUpload, store } = await setup();
    let choose: (paths: string[]) => void = () => undefined;
    local.pickFiles.mockReturnValue(new Promise((resolve) => { choose = resolve; }));
    const started = chooseAndUpload("a", "/srv", "files");
    await store.open("a", "/etc");
    choose(["/local/one"]);
    await started;
    await settle();
    expect(argsOf("upload_path").map((args) => args.remotePath)).toEqual(["/srv"]);
  });

  it("asks about each taken name in turn and replaces only what was agreed to", async () => {
    const { uploadPaths, openConfirm } = await setup();
    reply = taken;
    uploadPaths("a", "/srv", ["/local/one", "/local/two"]);
    await settle();
    expect(openConfirm.value?.text.join(" ")).toContain("/srv");
    openConfirm.value?.answer(true);
    await settle();
    expect(openConfirm.value).not.toBeNull();
    openConfirm.value?.answer(false);
    await settle();
    expect(openConfirm.value).toBeNull();
    expect(argsOf("upload_path").filter((args) => args.overwrite === true).map((args) => args.localPath)).toEqual(["/local/one"]);
  });

  it("does not ask on another server and records that nothing was uploaded", async () => {
    const { uploadPaths, store, openConfirm, operations } = await setup();
    reply = (command, args) => new Promise((resolve, reject) => {
      held.push(() => { try { resolve(taken(command, args)); } catch (error) { reject(error); } });
    });
    uploadPaths("a", "/srv", ["/local/one"]);
    await settle();
    // Пользователь ушёл на другой сервер раньше, чем сервер ответил «файл уже есть».
    store.leave("a");
    store.prepare("b", "/srv");
    await store.enter("b");
    held.shift()?.();
    await settle();
    expect(openConfirm.value).toBeNull();
    expect(argsOf("upload_path")).toHaveLength(1);
    const outcome = operations.value.results.find((result) => result.serverId === "a" && result.outcome === "failed");
    expect(outcome?.message).toContain("/srv");
  });

  it("does not ask when the folder on the screen is no longer the destination", async () => {
    const { uploadPaths, store, openConfirm } = await setup();
    reply = (command, args) => new Promise((resolve, reject) => {
      held.push(() => { try { resolve(taken(command, args)); } catch (error) { reject(error); } });
    });
    uploadPaths("a", "/srv", ["/local/one"]);
    await settle();
    await store.open("a", "/etc");
    held.shift()?.();
    await settle();
    expect(openConfirm.value).toBeNull();
    expect(argsOf("upload_path")).toHaveLength(1);
  });

  it("downloads one file where the user said and several entries into one folder", async () => {
    const { downloadEntries } = await setup();
    local.pickSaveTarget.mockResolvedValueOnce(null);
    await downloadEntries("a", [entry("notes.txt")]);
    await settle();
    expect(argsOf("download_path")).toHaveLength(0);
    local.pickSaveTarget.mockResolvedValueOnce("/local/saved.txt");
    await downloadEntries("a", [entry("notes.txt")]);
    local.pickFolder.mockResolvedValueOnce("/local/dl");
    await downloadEntries("a", [entry("notes.txt"), entry("alpha", "directory")]);
    await settle();
    expect(argsOf("download_path").map((args) => [args.remotePath, args.localPath, args.intoFolder])).toEqual([
      ["/srv/notes.txt", "/local/saved.txt", false],
      // Имя в папке строит бэкенд: он знает, какое имя система примет.
      ["/srv/notes.txt", "/local/dl", true],
      ["/srv/alpha", "/local/dl", true],
    ]);
  });

  it("asks for the path in words when the system window does not open", async () => {
    const { chooseAndUpload, pathPrompt } = await setup();
    local.pickFiles.mockRejectedValue(new Error("no portal"));
    const started = chooseAndUpload("a", "/srv", "files");
    await settle();
    expect(pathPrompt.value?.title).not.toBe("");
    pathPrompt.value?.answer("  /local/typed.bin ");
    await started;
    await settle();
    expect(pathPrompt.value).toBeNull();
    expect(argsOf("upload_path").map((args) => args.localPath)).toEqual(["/local/typed.bin"]);
  });
});
