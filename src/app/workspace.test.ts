/** Проверки вкладок: восстановление, подключение только по просьбе, блокировка вопросом. */
import { createPinia, setActivePinia } from "pinia";
import { nextTick } from "vue";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { connectLegacy, legacy, publish, reportConnectionClosed, reportServerSaved, type LegacyCommands, type LegacyState } from "@/legacy/bridge";
import type { ServerProfile, WorkspaceState } from "@/shared/api/models";
import { closeAllSessions, openSession } from "@/shared/api/sessions";
import type { Operation } from "@/shared/lib/operation-queue";
import { openConfirm } from "@/shared/ui/confirm";
import { useWorkspace } from "./workspace";

const backend = vi.hoisted(() => ({ getWorkspace: vi.fn(), saveWorkspace: vi.fn() }));
vi.mock("@/shared/api/backend", () => backend);
/** Операции серверов: тест сам говорит, какая работа не закончена. */
const queue = vi.hoisted(() => ({
  workOf: vi.fn<(serverId: string) => Operation[]>(() => []),
  dropQueuedOperations: vi.fn<(serverId: string) => void>(),
  /** Подключение сеанса: тест сам говорит, чем оно кончится. */
  runOperation: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
  cancelRead: vi.fn<(slot: string) => void>(),
}));
vi.mock("@/shared/api/operations", () => queue);

/** Действие или передача сервера `b`. */
function work(command: string, state: Operation["state"], subject?: string): Operation {
  return { id: `${command}-${state}`, command, kind: "long", serverId: "b", subject, state, createdAt: 0, cancelling: false };
}

/** Сохранённый сервер; вкладкам важен только идентификатор. */
function server(id: string): ServerProfile {
  return { id, name: id, host: "", username: "", port: 22, authMethod: "password", tags: [], notes: "", favorite: false, createdAt: "", updatedAt: "" };
}

/** Меняет часть состояния старого кода и ждёт, пока каркас его прочитает. */
async function update(change: Partial<LegacyState>): Promise<void> {
  publish({ ...legacy.value, ...change });
  await nextTick();
}

/** Старый код: сразу показывает раздел сервера, который просят показать. */
const commands = {
  show: vi.fn<LegacyCommands["show"]>((serverId, section) => {
    publish({ ...legacy.value, location: { serverId, section } });
    return true;
  }),
  hide: vi.fn<LegacyCommands["hide"]>(() => {
    if (legacy.value.location) publish({ ...legacy.value, location: null });
    return true;
  }),
  disconnect: vi.fn<LegacyCommands["disconnect"]>(() => Promise.resolve()),
  addServer: vi.fn(),
  editServer: vi.fn(),
  duplicateServer: vi.fn(),
  deleteServer: vi.fn(),
  openVault: vi.fn(),
  dismissError: vi.fn(),
  reload: vi.fn(),
} satisfies LegacyCommands;

let current: ReturnType<typeof useWorkspace> | undefined;

/** Хранилище вкладок после запуска с сохранённым состоянием. */
async function start(stored: WorkspaceState = { tabs: [], activeServerId: null }) {
  backend.getWorkspace.mockResolvedValue(stored);
  current = useWorkspace();
  await current.restore();
  return current;
}

const threeTabs: WorkspaceState = { tabs: [{ serverId: "a", section: "overview" }, { serverId: "b", section: "files" }, { serverId: "c", section: "logs" }], activeServerId: "b" };

describe("workspace", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    queue.workOf.mockReturnValue([]);
    backend.saveWorkspace.mockResolvedValue(undefined);
    setActivePinia(createPinia());
    connectLegacy(commands);
    publish({ ready: true, error: "", servers: ["a", "b", "c"].map(server), dialogOpen: false, location: null });
  });

  // Мост общий на все проверки: прежнее хранилище не должно на него отвечать.
  afterEach(() => { current?.$dispose(); });

  it("restores the tabs without connecting", async () => {
    const workspace = await start(threeTabs);
    expect(workspace.tabs.map((tab) => tab.section)).toEqual(["overview", "files", "logs"]);
    expect(workspace.activeId).toBe("b");
    workspace.activate("c");
    workspace.openSection("disk");
    expect(workspace.active).toEqual({ serverId: "c", section: "disk" });
    expect(workspace.showsLegacy).toBe(false);
    expect(commands.show).not.toHaveBeenCalled();
  });

  it("opens an unknown section on the overview", async () => {
    const workspace = await start({ tabs: [{ serverId: "a", section: "holograms" }], activeServerId: "a" });
    expect(workspace.active?.section).toBe("overview");
  });

  it("connects when asked and keeps the restored section", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    expect(commands.show).toHaveBeenLastCalledWith("b", "files");
    expect(workspace.showsLegacy).toBe(true);
    expect(workspace.tabs.length).toBe(3);
  });

  it("keeps one tab per server and a section for each tab", async () => {
    const workspace = await start();
    workspace.connect("a");
    workspace.openSection("services");
    workspace.connect("b");
    workspace.openSection("files");
    workspace.connect("a");
    expect(workspace.tabs).toEqual([{ serverId: "a", section: "services" }, { serverId: "b", section: "files" }]);
    expect(commands.show).toHaveBeenLastCalledWith("a", "services");
  });

  it("changes nothing while a question is open", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    await update({ dialogOpen: true });
    vi.clearAllMocks();
    workspace.openSection("cron");
    workspace.activate("a");
    workspace.connect("c");
    workspace.closeTab("b");
    workspace.disconnect("b");
    expect(workspace.active).toEqual({ serverId: "b", section: "files" });
    expect(workspace.tabs.length).toBe(3);
    expect(commands.show).not.toHaveBeenCalled();
    expect(commands.hide).not.toHaveBeenCalled();
    expect(commands.disconnect).not.toHaveBeenCalled();
  });

  it("follows a move made inside the old screen", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    await update({ location: { serverId: "b", section: "disk" } });
    expect(workspace.active?.section).toBe("disk");
  });

  it("closes the connection together with the tab and shows the neighbour", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    await expect(workspace.closeTab("b")).resolves.toBe(true);
    expect(commands.disconnect).toHaveBeenCalledWith("b");
    expect(workspace.activeId).toBe("c");
    await workspace.closeTab("c");
    await workspace.closeTab("a");
    expect(workspace.activeId).toBeNull();
    expect(commands.disconnect).toHaveBeenCalledTimes(1);
    expect(openConfirm.value).toBeNull();
  });

  it("asks before closing a tab whose server has unfinished work", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    queue.workOf.mockReturnValue([work("package_action", "running"), work("upload_path", "queued", "site.tar")]);

    const staying = workspace.closeTab("b");
    await nextTick();
    expect(queue.workOf).toHaveBeenCalledWith("b");
    expect(openConfirm.value?.title).toContain("b");
    expect(openConfirm.value?.text.join(" ")).toContain("site.tar");
    openConfirm.value?.answer(false);
    await expect(staying).resolves.toBe(false);
    expect(workspace.tabs.length).toBe(3);
    expect(commands.disconnect).not.toHaveBeenCalled();
    expect(queue.dropQueuedOperations).not.toHaveBeenCalled();

    const leaving = workspace.closeTab("b");
    await nextTick();
    openConfirm.value?.answer(true);
    await expect(leaving).resolves.toBe(true);
    expect(queue.dropQueuedOperations).toHaveBeenCalledWith("b");
    expect(commands.disconnect).toHaveBeenCalledWith("b");
    expect(workspace.tabs.map((tab) => tab.serverId)).toEqual(["a", "c"]);
  });

  it("asks before disconnecting from a server with unfinished work", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    queue.workOf.mockReturnValue([work("upload_path", "running", "site.tar")]);
    const staying = workspace.disconnect("b");
    await nextTick();
    openConfirm.value?.answer(false);
    await staying;
    expect(workspace.showsLegacy).toBe(true);
    const leaving = workspace.disconnect("b");
    await nextTick();
    openConfirm.value?.answer(true);
    await leaving;
    expect(workspace.showsLegacy).toBe(false);
    expect(queue.dropQueuedOperations).toHaveBeenCalledWith("b");
    expect(commands.disconnect).toHaveBeenCalledWith("b");
  });

  it("drops the queue of a server whose connection the old code closed", async () => {
    await start(threeTabs);
    reportConnectionClosed("c");
    expect(queue.dropQueuedOperations).toHaveBeenCalledWith("c");
  });

  it("does not reconnect on its own after the connection is gone", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    await nextTick();
    vi.clearAllMocks();
    await update({ location: null });
    expect(workspace.showsLegacy).toBe(false);
    expect(workspace.activeId).toBe("b");
    expect(commands.show).not.toHaveBeenCalled();
  });

  it("does not try again on its own when a connection failed behind the user's back", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    workspace.connect("c");
    await nextTick();
    // Подключение к серверу оставленной вкладки не удалось, пока показана другая.
    queue.runOperation.mockRejectedValueOnce({ kind: "connectionFailed", step: "authentication" });
    await expect(openSession("b")).rejects.toBeDefined();
    await nextTick();
    vi.clearAllMocks();
    workspace.activate("b");
    expect(workspace.activeId).toBe("b");
    expect(workspace.showsLegacy).toBe(false);
    expect(commands.show).not.toHaveBeenCalled();
    // Сервер соседней вкладки это не затронуло.
    workspace.activate("c");
    expect(workspace.showsLegacy).toBe(true);
    // Новая попытка — только по просьбе.
    workspace.connect("b");
    expect(commands.show).toHaveBeenCalledWith("b", "files");
    expect(workspace.showsLegacy).toBe(true);
    closeAllSessions();
  });

  it("does not reconnect to a server whose connection the old code closed", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    workspace.connect("c");
    await nextTick();
    vi.clearAllMocks();
    reportConnectionClosed("b");
    workspace.activate("b");
    expect(workspace.showsLegacy).toBe(false);
    expect(commands.show).not.toHaveBeenCalled();
  });

  it("leaves the failure of one server behind when another tab is shown", async () => {
    const workspace = await start(threeTabs);
    await update({ error: "No route to host" });
    workspace.openSection("disk");
    expect(commands.dismissError).not.toHaveBeenCalled();
    workspace.activate("c");
    expect(commands.dismissError).toHaveBeenCalledTimes(1);
  });

  it("drops the tab of a deleted server", async () => {
    const workspace = await start(threeTabs);
    await update({ servers: ["a", "c"].map(server) });
    expect(workspace.tabs.map((tab) => tab.serverId)).toEqual(["a", "c"]);
    expect(workspace.activeId).toBe("c");
  });

  it("connects again when a connected server is saved with a test", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    await nextTick();
    // Сохранение закрыло прежнее подключение, и тут же пользователь просит новое: оно ещё не готово.
    commands.show.mockImplementationOnce((serverId, section) => { publish({ ...legacy.value, location: { serverId, section } }); return true; });
    reportConnectionClosed("b");
    publish({ ...legacy.value, location: null });
    reportServerSaved({ serverId: "b", created: false, connect: true });
    await nextTick();
    expect(workspace.showsLegacy).toBe(true);
    expect(legacy.value.location?.serverId).toBe("b");
  });

  it("keeps the neighbour connected when the server of the shown tab is deleted", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("c");
    workspace.connect("b");
    await update({ servers: ["a", "c"].map(server), location: null });
    await nextTick();
    expect(workspace.activeId).toBe("c");
    expect(workspace.showsLegacy).toBe(true);
    expect(legacy.value.location?.serverId).toBe("c");
  });

  it("shows a new server without connecting and connects after a test", async () => {
    const workspace = await start();
    reportServerSaved({ serverId: "a", created: true, connect: false });
    expect(workspace.activeId).toBe("a");
    expect(commands.show).not.toHaveBeenCalled();
    reportServerSaved({ serverId: "b", created: false, connect: false });
    expect(workspace.tabs.length).toBe(1);
    reportServerSaved({ serverId: "b", created: false, connect: true });
    expect(commands.show).toHaveBeenCalledWith("b", "overview");
  });

  it("moves tabs and saves the result", async () => {
    const workspace = await start(threeTabs);
    workspace.moveTab("a", 2);
    expect(workspace.tabs.map((tab) => tab.serverId)).toEqual(["b", "c", "a"]);
    workspace.moveTab("a", 99);
    await nextTick();
    expect(backend.saveWorkspace).toHaveBeenLastCalledWith({ tabs: [{ serverId: "b", section: "files" }, { serverId: "c", section: "logs" }, { serverId: "a", section: "overview" }], activeServerId: "b" });
  });
});
