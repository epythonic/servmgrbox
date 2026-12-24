/** Проверки редактора: каждый исход записи, конфликт версий с выбором, отмена и вопрос перед потерей текста. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RemoteWriteResult } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, networkTool: "ss", journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };
const path = "/etc/app.conf";

/** Что бэкенд ответит на чтение и запись файла. */
let read: () => unknown = () => ({ content: "port=80\n", sha256: "sha-open", lineEnding: "crlf" });
let write: (args: Record<string, unknown>) => unknown = () => ({ status: "saved", sha256: "sha-new", inPlace: false });

/** Аргументы записей, дошедших до бэкенда. */
function writes(): Record<string, unknown>[] {
  return tauri.invoke.mock.calls.filter(([command]) => command === "write_remote_file").map(([, args]) => args ?? {});
}

/** Редактор с открытым файлом на подключённом сервере `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { setLanguage } = await import("@/shared/i18n");
  const { useEditor } = await import("./editor");
  const { useFiles } = await import("./store");
  const confirm = await import("@/shared/ui/confirm");
  const { operations } = await import("@/shared/api/operations");
  setLanguage("ru");
  await sessions.openSession("a");
  const editor = useEditor();
  await editor.open("a", path);
  return { editor, files: useFiles(), ...confirm, ...sessions, operations };
}

describe("file editor", () => {
  beforeEach(() => {
    read = () => ({ content: "port=80\n", sha256: "sha-open", lineEnding: "crlf" });
    write = () => ({ status: "saved", sha256: "sha-new", inPlace: false });
    tauri.invoke.mockReset();
    tauri.invoke.mockImplementation((command, args) => {
      const serverId = typeof args?.serverId === "string" ? args.serverId : "";
      if (command === "connect_server") return Promise.resolve({ serverId, connectedAt: "now", capabilities });
      if (command === "list_remote_folder") return Promise.resolve({ items: [], hasMore: false, total: 0, hiddenCount: 0, truncated: false });
      try {
        if (command === "read_remote_file") return Promise.resolve(read());
        if (command === "write_remote_file") return Promise.resolve(write(args ?? {}));
      } catch (error) {
        return Promise.reject(error);
      }
      return Promise.resolve(null);
    });
  });

  it("opens the file with the version it read and is not dirty", async () => {
    const { editor } = await setup();
    expect(editor.stateOf("a")).toMatchObject({ path, content: "port=80\n", sha256: "sha-open", lineEnding: "crlf", conflict: null, notice: [], saving: false });
    expect(editor.isDirty("a")).toBe(false);
    editor.type("a", "port=8080\n");
    expect(editor.isDirty("a")).toBe(true);
  });

  it("saves over the version it opened, with its line ending, and closes", async () => {
    const { editor } = await setup();
    editor.type("a", "port=8080\n");
    await editor.save("a");
    expect(writes()).toEqual([expect.objectContaining({ serverId: "a", path, content: "port=8080\n", lineEnding: "crlf", expectedSha256: "sha-open" })]);
    expect(editor.stateOf("a")).toBeNull();
  });

  it("shows why a file cannot be opened on the screen of the folder", async () => {
    read = () => { throw { kind: "fileFailed", reason: "notUtf8", path: "/etc/latin", detail: "" }; };
    const { editor, files } = await setup();
    expect(editor.stateOf("a")).toBeNull();
    expect(files.stateOf("a").notice?.failed).toBe(true);
    expect(files.stateOf("a").notice?.text[0]).toContain("не в UTF-8");
  });

  it("keeps the text and offers a choice when the file changed on the server", async () => {
    const { editor } = await setup();
    write = () => ({ status: "changed", current: "sha-theirs" });
    editor.type("a", "mine\n");
    await editor.save("a");
    expect(editor.stateOf("a")).toMatchObject({ content: "mine\n", conflict: { current: "sha-theirs" }, saving: false, notice: [] });
    // Замена идёт поверх версии, о которой сообщил сервер, а не той, что открывали.
    write = () => ({ status: "saved", sha256: "sha-mine", inPlace: false });
    await editor.overwrite("a");
    expect(writes().at(-1)).toMatchObject({ content: "mine\n", expectedSha256: "sha-theirs" });
    expect(editor.stateOf("a")).toBeNull();
  });

  it("creates the file again when it was deleted on the server", async () => {
    const { editor } = await setup();
    write = () => ({ status: "changed", current: null });
    editor.type("a", "again\n");
    await editor.save("a");
    expect(editor.stateOf("a")?.conflict).toEqual({ current: null });
    write = () => ({ status: "saved", sha256: "sha-again", inPlace: false });
    await editor.overwrite("a");
    expect(writes().at(-1)).toMatchObject({ expectedSha256: null });
  });

  it("reports every other outcome in the editor and keeps the text", async () => {
    const outcomes: [RemoteWriteResult, string][] = [
      [{ status: "refused", reason: "notWritten", message: "This file cannot be written by the connected user" }, "Сервер отказал в записи этого файла."],
      [{ status: "refused", reason: "missingProgram", message: "" }, "нет программы"],
      [{ status: "restored", backup: "/etc/.servmgrbox-1/backup" }, "/etc/.servmgrbox-1/backup"],
      [{ status: "damaged", backup: "/etc/.servmgrbox-2/backup" }, "верните её на место"],
      [{ status: "unknown", message: "connection lost" }, "неизвестно"],
    ];
    for (const [outcome, expected] of outcomes) {
      const { editor } = await setup();
      write = () => outcome;
      editor.type("a", `typed for ${outcome.status}\n`);
      await editor.save("a");
      const state = editor.stateOf("a");
      expect(state?.content, outcome.status).toBe(`typed for ${outcome.status}\n`);
      expect(state?.saving, outcome.status).toBe(false);
      expect(state?.notice.join(" "), outcome.status).toContain(expected);
      expect(editor.isDirty("a")).toBe(true);
    }
  });

  it("shows the message of the write script as it is next to the reason", async () => {
    const { editor } = await setup();
    write = () => ({ status: "refused", reason: "notWritten", message: "This file has file capabilities" });
    await editor.save("a");
    expect(editor.stateOf("a")?.notice).toEqual(["Файл не сохранён.", "Сервер отказал в записи этого файла.", "Сообщение сервера: This file has file capabilities"]);
  });

  it("reports an error of the save and keeps the editor open", async () => {
    const { editor } = await setup();
    write = () => { throw { kind: "message", message: "Reopen the file before saving it" }; };
    editor.type("a", "x\n");
    await editor.save("a");
    expect(editor.stateOf("a")?.notice).toEqual(["Сохранить не удалось.", "Reopen the file before saving it"]);
  });

  it("does not let the text change or the editor close while it is saving", async () => {
    const { editor } = await setup();
    let finish: (value: unknown) => void = () => undefined;
    write = () => new Promise((resolve) => { finish = resolve; });
    editor.type("a", "slow\n");
    const saving = editor.save("a");
    await Promise.resolve();
    expect(editor.stateOf("a")?.saving).toBe(true);
    editor.type("a", "typed during the save\n");
    expect(editor.stateOf("a")?.content).toBe("slow\n");
    expect(await editor.close("a")).toBe(false);
    // Второе сохранение, пока идёт первое, не начинается.
    await editor.save("a");
    for (let step = 0; step < 5; step += 1) await new Promise((resolve) => setTimeout(resolve, 0));
    expect(writes().length).toBe(1);
    finish({ status: "refused", reason: "notWritten", message: "" });
    await saving;
    expect(editor.stateOf("a")).toMatchObject({ saving: false, content: "slow\n" });
  });

  it("leaves the editor as it was when the save is cancelled before anything was written", async () => {
    const { editor, operations } = await setup();
    const { cancelOperation } = await import("@/shared/api/operations");
    write = () => Promise.reject({ kind: "cancelled", message: "Operation cancelled" });
    editor.type("a", "kept\n");
    const saving = editor.save("a");
    const id = operations.value.active.find((operation) => operation.command === "write_remote_file")?.id;
    if (id) cancelOperation(id);
    await saving;
    expect(editor.stateOf("a")).toMatchObject({ content: "kept\n", saving: false, notice: [], conflict: null });
  });

  it("asks before closing or reloading over unsaved text", async () => {
    const { editor, openConfirm } = await setup();
    expect(await editor.close("a")).toBe(true);
    await editor.open("a", path);
    editor.type("a", "mine\n");
    const closing = editor.close("a");
    expect(openConfirm.value?.title).toBe("Отказаться от изменений?");
    openConfirm.value?.answer(false);
    expect(await closing).toBe(false);
    expect(editor.stateOf("a")?.content).toBe("mine\n");

    read = () => ({ content: "theirs\n", sha256: "sha-theirs", lineEnding: "lf" });
    const declined = editor.reload("a");
    openConfirm.value?.answer(false);
    await declined;
    expect(editor.stateOf("a")?.content).toBe("mine\n");
    const reloading = editor.reload("a");
    openConfirm.value?.answer(true);
    await reloading;
    expect(editor.stateOf("a")).toMatchObject({ content: "theirs\n", sha256: "sha-theirs", lineEnding: "lf", conflict: null });
    expect(editor.isDirty("a")).toBe(false);

    editor.type("a", "again\n");
    const agreed = editor.close("a");
    openConfirm.value?.answer(true);
    expect(await agreed).toBe(true);
    expect(editor.stateOf("a")).toBeNull();
  });

  it("keeps the text out of reach while the version of the server is being read", async () => {
    const { editor } = await setup();
    let answer: (value: unknown) => void = () => undefined;
    read = () => new Promise((resolve) => { answer = resolve; });
    const reloading = editor.reload("a");
    await new Promise((resolve) => setTimeout(resolve, 0));
    // Набранное во время чтения пропало бы с ответом без вопроса: оно не принимается.
    editor.type("a", "typed while reading\n");
    expect(editor.stateOf("a")?.content).toBe("port=80\n");
    answer({ content: "port=81\n", sha256: "sha-server", lineEnding: "lf" });
    await reloading;
    expect(editor.stateOf("a")).toMatchObject({ content: "port=81\n", sha256: "sha-server" });
  });

  it("does not bring back an editor that was closed while it was being reloaded", async () => {
    const { editor } = await setup();
    let answer: (value: unknown) => void = () => undefined;
    read = () => new Promise((resolve) => { answer = resolve; });
    const reloading = editor.reload("a");
    await new Promise((resolve) => setTimeout(resolve, 0));
    await editor.close("a");
    expect(editor.stateOf("a")).toBeNull();
    answer({ content: "port=81\n", sha256: "sha-server", lineEnding: "lf" });
    await reloading;
    expect(editor.stateOf("a")).toBeNull();
  });

  it("names the reason of a refused save in words", async () => {
    const { editor } = await setup();
    write = () => { throw { kind: "fileFailed", reason: "tooLarge", path, detail: "" }; };
    editor.type("a", "x\n");
    await editor.save("a");
    const notice = editor.stateOf("a")?.notice.join(" ") ?? "";
    expect(notice).not.toContain("[object Object]");
    expect(notice).toContain(path);
  });

  it("closes with the session and reports a late outcome in the list of operations", async () => {
    const { editor, closeSession, operations } = await setup();
    let finish: (value: unknown) => void = () => undefined;
    write = () => new Promise((resolve) => { finish = resolve; });
    editor.type("a", "x\n");
    const saving = editor.save("a");
    await Promise.resolve();
    closeSession("a");
    expect(editor.stateOf("a")).toBeNull();
    finish({ status: "damaged", backup: "/etc/.servmgrbox-3/backup" });
    await saving;
    const told = operations.value.results.find((result) => result.command === undefined);
    expect(told).toMatchObject({ serverId: "a", outcome: "failed" });
    expect(told?.message).toContain("/etc/.servmgrbox-3/backup");
  });
});
