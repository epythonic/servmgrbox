/** Проверки действий экрана «Файлы»: вопрос об удалении, отказ, точный итог действия над несколькими записями. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { BatchOutcome, FolderEntry } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, networkTool: "ss", journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };

/** Запись папки `/srv` с этим именем. */
function entry(name: string, kind: FolderEntry["kind"] = "file"): FolderEntry {
  return { name, path: `/srv/${name}`, kind, sizeBytes: 1, modifiedAt: 1, mode: 0o644, uid: 0, gid: 0, owner: "root", group: "root", hidden: false, link: null };
}

/** Что бэкенд ответит на действие; чтение папки всегда отвечает пустой страницей. */
let reply: (command: string, args?: Record<string, unknown>) => unknown = () => null;

/** Команды, дошедшие до бэкенда, кроме подключения. */
function sent(): string[] {
  return tauri.invoke.mock.calls.map(([command]) => command).filter((command) => command !== "connect_server");
}

/** Модули с чистыми сеансами, очередью и подключённым сервером `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const { openSession } = await import("@/shared/api/sessions");
  const { setLanguage } = await import("@/shared/i18n");
  const actions = await import("./actions");
  const { useFiles } = await import("./store");
  const confirm = await import("@/shared/ui/confirm");
  const { operations } = await import("@/shared/api/operations");
  setLanguage("ru");
  await openSession("a");
  return { ...actions, store: useFiles(), ...confirm, operations };
}

/** Ждёт, пока очередь и хранилище обработают ответы. */
async function settle(): Promise<void> {
  for (let step = 0; step < 5; step += 1) await new Promise((resolve) => setTimeout(resolve, 0));
}

describe("file actions", () => {
  beforeEach(() => {
    reply = () => null;
    tauri.invoke.mockReset();
    tauri.invoke.mockImplementation((command, args) => {
      const serverId = typeof args?.serverId === "string" ? args.serverId : "";
      if (command === "connect_server") return Promise.resolve({ serverId, connectedAt: "now", capabilities });
      if (command === "list_remote_folder") return Promise.resolve({ items: [], hasMore: false, total: 0, hiddenCount: 0, truncated: false });
      try {
        return Promise.resolve(reply(command, args));
      } catch (error) {
        return Promise.reject(error);
      }
    });
  });

  it("names what is deleted, in quotes, and counts the rest", async () => {
    const { deleteQuestion } = await setup();
    const few = deleteQuestion([entry("cache", "directory"), entry("old.log "), entry("current", "symlink")]);
    expect(few.text[0]).toBe('Будет удалено: "cache", "old.log ", "current".');
    expect(few.text).toContain("Папки удаляются со всем содержимым.");
    expect(few.text.some((line) => line.includes("ссылка удаляется сама"))).toBe(true);
    const many = deleteQuestion(Array.from({ length: 8 }, (_, index) => entry(`f${index}`)));
    expect(many.text[0]).toBe('Будет удалено: "f0", "f1", "f2", "f3", "f4" и ещё 3.');
    expect(many.text).not.toContain("Папки удаляются со всем содержимым.");
  });

  it("records a refusal in the list of operations in words, not as an object", async () => {
    const { createEntry, operations } = await setup();
    reply = () => { throw { kind: "fileFailed", reason: "exists", path: "/srv/alpha", detail: "" }; };
    await expect(createEntry("a", "/srv", "alpha", "folder")).rejects.toMatchObject({ reason: "exists" });
    const failed = operations.value.results.find((result) => result.outcome === "failed");
    expect(failed?.message).toBe("Имя уже занято: /srv/alpha");
  });

  it("rereads the folder when an action was interrupted and may have run", async () => {
    const { renameEntry, store } = await setup();
    store.prepare("a", "/srv");
    await store.enter("a");
    const reads = (): number => tauri.invoke.mock.calls.filter(([command]) => command === "list_remote_folder").length;
    const before = reads();
    reply = () => { throw { kind: "cancelled", message: "Operation cancelled" }; };
    await expect(renameEntry("a", entry("a.txt"), "b.txt")).rejects.toMatchObject({ outcome: "interrupted" });
    await settle();
    expect(reads()).toBeGreaterThan(before);
  });

  it("sends nothing when the user refuses to delete", async () => {
    const { deleteEntries, openConfirm } = await setup();
    const done = deleteEntries("a", [entry("a.txt")]);
    openConfirm.value?.answer(false);
    await done;
    expect(sent()).toEqual([]);
  });

  it("deletes after the agreement and says nothing when everything is gone", async () => {
    const { deleteEntries, openConfirm, store } = await setup();
    reply = () => ({ done: 2, total: 2, skipped: [], stopped: null } satisfies BatchOutcome);
    await store.enter("a");
    const done = deleteEntries("a", [entry("a.txt"), entry("b.txt")]);
    openConfirm.value?.answer(true);
    await done;
    expect(tauri.invoke).toHaveBeenCalledWith("delete_remote_paths", expect.objectContaining({ serverId: "a", paths: ["/srv/a.txt", "/srv/b.txt"] }));
    expect(store.stateOf("a").notice).toBeNull();
    // Папка перечитана: один раз при показе экрана и ещё раз после действия.
    expect(sent().filter((command) => command === "list_remote_folder").length).toBe(2);
  });

  it("names how far a partial deletion went and records it as a failure", async () => {
    const { deleteEntries, openConfirm, store, operations } = await setup();
    reply = () => ({ done: 2, total: 5, skipped: [], stopped: { reason: "permissionDenied", path: "/srv/locked/c", detail: "Permission denied" } } satisfies BatchOutcome);
    const done = deleteEntries("a", [1, 2, 3, 4, 5].map((index) => entry(`f${index}`)));
    openConfirm.value?.answer(true);
    await done;
    const notice = store.stateOf("a").notice;
    expect(notice?.failed).toBe(true);
    expect(notice?.text[0]).toBe("Удалено записей: 2 из 5.");
    expect(notice?.text).toContain("Действие остановилось на записи /srv/locked/c.");
    expect(notice?.text).toContain("Нет прав: /srv/locked/c");
    expect(notice?.text).toContain("Сообщение сервера: Permission denied");
    await settle();
    // Команда ответила, и список назвал бы её удачной: неполный итог записан отдельно.
    expect(operations.value.results.some((result) => result.outcome === "failed" && result.command === undefined && result.serverId === "a")).toBe(true);
  });

  it("names the links whose permissions were skipped without calling it a failure", async () => {
    const { describeBatch } = await setup();
    const skipped = describeBatch({ done: 1, total: 2, skipped: ["/srv/link"], stopped: null }, "changed");
    expect(skipped).toEqual({ text: ['Права ссылок не менялись: "/srv/link".'], failed: false });
    expect(describeBatch({ done: 2, total: 2, skipped: [], stopped: null }, "changed")).toBeNull();
    const cancelled = describeBatch({ done: 0, total: 1, skipped: [], stopped: { reason: "cancelled", path: "/srv/big", detail: "" } }, "deleted");
    expect(cancelled?.failed).toBe(true);
    expect(cancelled?.text.at(-1)).toContain("могла быть удалена частично");
  });

  it("lets the form show a refusal to create or rename", async () => {
    const { createEntry, renameEntry } = await setup();
    const taken = { kind: "fileFailed", reason: "exists", path: "/srv/app.conf", detail: "" };
    reply = () => { throw taken; };
    await expect(createEntry("a", "/srv", "app.conf", "file")).rejects.toBe(taken);
    await expect(renameEntry("a", entry("new.conf"), "app.conf")).rejects.toBe(taken);
    expect(tauri.invoke).toHaveBeenCalledWith("create_remote_file", expect.objectContaining({ path: "/srv/app.conf" }));
    expect(tauri.invoke).toHaveBeenCalledWith("rename_remote_path", expect.objectContaining({ path: "/srv/new.conf", newName: "app.conf" }));
  });

  it("creates in the root without a double slash and keeps spaces of the name", async () => {
    const { createEntry } = await setup();
    await createEntry("a", "/", " data ", "folder");
    expect(tauri.invoke).toHaveBeenCalledWith("create_remote_folder", expect.objectContaining({ path: "/ data " }));
  });

  it("shows the error of a failed deletion on the screen", async () => {
    const { deleteEntries, openConfirm, store } = await setup();
    reply = () => { throw { kind: "fileFailed", reason: "protectedPath", path: "/", detail: "" }; };
    const done = deleteEntries("a", [entry("a.txt")]);
    openConfirm.value?.answer(true);
    await done;
    expect(store.stateOf("a").notice).toEqual({ text: ["Этот путь приложение не трогает: /"], failed: true });
  });
});
