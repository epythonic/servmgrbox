/** Проверки вкладок: восстановление, подключение только по просьбе, блокировка вопросом, экраны каркаса и старые. */
import { createPinia, setActivePinia } from "pinia";
import { nextTick } from "vue";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { connectLegacy, legacy, publish, reportConnectionClosed, reportOpenFolder, reportServerSaved, type LegacyCommands, type LegacyState } from "@/legacy/bridge";
import { useContainers } from "@/features/containers/store";
import { useFiles } from "@/features/files/store";
import { useServices } from "@/features/services/store";
import { useTunnels } from "@/features/tunnels/store";
import type { ServerProfile, WorkspaceState } from "@/shared/api/models";
import { closeAllSessions, closeSession, openSession, sessionOf } from "@/shared/api/sessions";
import { holdNavigation } from "@/shared/lib/navigation-lock";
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
// Как в приложении: «Обзор» показывает каркас, остальные разделы — старый код.
vi.mock("./screens", () => ({ screenOf: (section: string) => (section === "overview" ? {} : null) }));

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

/** Ждёт, пока разойдутся обещания подключения и каркас их заметит. */
async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
}

/** Старый код: показывает раздел и, как настоящий, открывает перед чтением сеанс сервера. */
const commands = {
  show: vi.fn<LegacyCommands["show"]>((serverId, section) => {
    publish({ ...legacy.value, location: { serverId, section } });
    void openSession(serverId).catch(() => undefined);
    return true;
  }),
  hide: vi.fn<LegacyCommands["hide"]>(() => {
    if (legacy.value.location) publish({ ...legacy.value, location: null });
    return true;
  }),
  disconnect: vi.fn<LegacyCommands["disconnect"]>((serverId) => {
    closeSession(serverId);
    return Promise.resolve();
  }),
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
    // Разовые ответы прошлой проверки не должны достаться следующей.
    queue.runOperation.mockReset();
    queue.runOperation.mockImplementation((_command, args) => Promise.resolve({ serverId: args?.serverId, connectedAt: "now", capabilities: {} }));
    closeAllSessions();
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

  it("opens a tab with the ports saved by an earlier version", async () => {
    const workspace = await start({ tabs: [{ serverId: "a", section: "sockets" }], activeServerId: "a" });
    expect(workspace.active?.section).toBe("sockets");
  });

  it("opens an unknown section on the overview", async () => {
    const workspace = await start({ tabs: [{ serverId: "a", section: "holograms" }], activeServerId: "a" });
    expect(workspace.active?.section).toBe("overview");
  });

  it("connects when asked and keeps the restored section", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    expect(commands.show).toHaveBeenLastCalledWith("b", "files", undefined);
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
    expect(commands.show).toHaveBeenLastCalledWith("a", "services", undefined);
  });

  it("hands the old screen what to open inside a section, and drops it when it may not leave", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("a");
    const target = { kind: "logs", container: "web" } as const;
    workspace.openSection("logs", target);
    expect(commands.show).toHaveBeenLastCalledWith("a", "logs", target);
    const release = holdNavigation();
    commands.show.mockClear();
    workspace.openSection("terminal", { kind: "terminal", command: "exec docker", title: "web" });
    release();
    workspace.openSection("terminal");
    expect(commands.show).toHaveBeenCalledTimes(1);
    expect(commands.show.mock.lastCall?.[2]).toBeUndefined();
  });

  it("changes nothing while a window of a screen holds the navigation", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("a");
    const release = holdNavigation();
    vi.clearAllMocks();
    workspace.openSection("cron");
    workspace.activate("b");
    workspace.connect("c");
    expect(await workspace.closeTab("a")).toBe(false);
    await workspace.disconnect("a");
    expect(workspace.active).toEqual({ serverId: "a", section: "overview" });
    expect(workspace.tabs.length).toBe(3);
    expect(commands.show).not.toHaveBeenCalled();
    expect(commands.disconnect).not.toHaveBeenCalled();
    release();
    workspace.activate("b");
    expect(workspace.active?.serverId).toBe("b");
  });

  it("shows the folder an old screen asked for in the files screen of the shell", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("a");
    await openSession("a");
    workspace.openSection("disk");
    reportOpenFolder("a", "/var/lib/docker");
    expect(workspace.active).toEqual({ serverId: "a", section: "files" });
    expect(useFiles().stateOf("a").path).toBe("/var/lib/docker");
    // При открытом окне экрана просьба не выполняется.
    const release = holdNavigation();
    workspace.openSection("disk");
    reportOpenFolder("a", "/etc");
    expect(useFiles().stateOf("a").path).toBe("/var/lib/docker");
    release();
  });

  it("prepares a screen of the shell for what it was asked to show, and not when it may not leave", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("a");
    await openSession("a");
    useContainers().setFilter("a", "stopped");
    workspace.openSection("containers", { kind: "containers", query: "shop" });
    expect(useContainers().stateOf("a")).toMatchObject({ filter: "all", lists: { containers: { query: "shop" } } });
    workspace.openSection("files", { kind: "folder", path: "/srv/shop" });
    expect(useFiles().stateOf("a").path).toBe("/srv/shop");
    useServices().setFilter("a", "failed");
    workspace.openSection("services", { kind: "services", query: "nginx.service" });
    expect(useServices().stateOf("a")).toMatchObject({ filter: "all", query: "nginx.service" });
    workspace.openSection("tunnels", { kind: "tunnel", host: "127.0.0.1", port: 5432 });
    expect(useTunnels().takeProposal("a")).toEqual({ host: "127.0.0.1", port: 5432 });
    const release = holdNavigation();
    workspace.openSection("containers", { kind: "containers", query: "other" });
    release();
    expect(useContainers().stateOf("a").lists.containers.query).toBe("shop");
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
    queue.workOf.mockReturnValue([work("run_package_change", "running"), work("upload_path", "queued", "site.tar")]);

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

  it("asks before closing a tab whose server keeps a tunnel", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    useTunnels().apply({ id: "db-tunnel", serverId: "b", revision: 1, state: { status: "running", since: 0, connections: 2, listens: null, narrowed: false, lastRefusal: null } });
    const staying = workspace.closeTab("b");
    await nextTick();
    expect(openConfirm.value?.text).toHaveLength(1);
    expect(openConfirm.value?.text[0]).toContain("db-tunnel");
    expect(openConfirm.value?.title).not.toMatch(/unfinished|незавершённая/u);
    openConfirm.value?.answer(false);
    await expect(staying).resolves.toBe(false);
    // Сеанс экрана закрылся сам, а туннель жив: вкладка забирает его с собой.
    closeSession("b");
    await nextTick();
    const leaving = workspace.closeTab("b");
    await nextTick();
    openConfirm.value?.answer(true);
    await expect(leaving).resolves.toBe(true);
    expect(commands.disconnect).toHaveBeenCalledWith("b");
    // Туннель другого сервера закрытию вкладки не мешает.
    await expect(workspace.closeTab("a")).resolves.toBe(true);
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
    let fail: (error: unknown) => void = () => undefined;
    queue.runOperation.mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject; }));
    workspace.connect("b");
    workspace.connect("c");
    await settle();
    // Подключение к серверу оставленной вкладки не удалось, пока показана другая.
    fail({ kind: "connectionFailed", step: "authentication" });
    await settle();
    expect(sessionOf("b")?.state).toBe("failed");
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
    expect(commands.show).toHaveBeenCalledWith("b", "files", undefined);
    expect(workspace.showsLegacy).toBe(true);
  });

  it("shows the screen of the shell for its section and the old screen for the rest", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("a");
    // Раздел каркаса: старый код убирает свой экран, сеанс открывает каркас.
    expect(commands.show).not.toHaveBeenCalled();
    expect(workspace.shown).toBe("connecting");
    await settle();
    expect(workspace.shown).toBe("screen");
    expect(sessionOf("a")?.state).toBe("connected");
    // В старый раздел и обратно: сервер остаётся подключённым.
    workspace.openSection("files");
    expect(commands.show).toHaveBeenLastCalledWith("a", "files", undefined);
    expect(workspace.shown).toBe("legacy");
    const connects = queue.runOperation.mock.calls.length;
    workspace.openSection("overview");
    await nextTick();
    expect(workspace.shown).toBe("screen");
    expect(legacy.value.location).toBeNull();
    expect(sessionOf("a")?.state).toBe("connected");
    expect(queue.runOperation.mock.calls.length).toBe(connects);
    // Старый код что-то сообщил, пока показан экран каркаса: вкладка не закрывается.
    await update({ error: "late" });
    expect(workspace.shown).toBe("screen");
  });

  it("opens the screen of the shell on a restored tab only after the user asks", async () => {
    const workspace = await start({ tabs: [{ serverId: "a", section: "overview" }], activeServerId: "a" });
    expect(workspace.shown).toBe("connect");
    expect(queue.runOperation).not.toHaveBeenCalled();
    workspace.connect("a");
    await settle();
    expect(workspace.shown).toBe("screen");
    expect(commands.show).not.toHaveBeenCalled();
  });

  it("returns to the connect card when the session of a shell screen fails or is refused", async () => {
    const workspace = await start({ tabs: [{ serverId: "a", section: "overview" }], activeServerId: "a" });
    queue.runOperation.mockRejectedValueOnce({ kind: "connectionFailed", step: "timeout" });
    workspace.connect("a");
    await settle();
    expect(workspace.shown).toBe("connect");
    expect(sessionOf("a")?.state).toBe("failed");
    // Пользователь отказался отвечать на вопрос о ключе: причины нет, но и подключения тоже.
    const { OperationCancelledError } = await import("@/shared/lib/operation-queue");
    queue.runOperation.mockRejectedValueOnce(new OperationCancelledError());
    workspace.connect("a");
    await settle();
    expect(workspace.shown).toBe("connect");
    expect(sessionOf("a")).toBeNull();
    workspace.connect("a");
    await settle();
    expect(workspace.shown).toBe("screen");
  });

  it("does not leave the screen of the shell while a question is open", async () => {
    const workspace = await start({ tabs: [{ serverId: "a", section: "overview" }, { serverId: "b", section: "files" }], activeServerId: "a" });
    workspace.connect("a");
    await settle();
    await update({ dialogOpen: true });
    vi.clearAllMocks();
    workspace.openSection("files");
    workspace.activate("b");
    expect(workspace.active).toEqual({ serverId: "a", section: "overview" });
    expect(workspace.shown).toBe("screen");
    expect(commands.show).not.toHaveBeenCalled();
    await update({ dialogOpen: false });
    workspace.openSection("files");
    expect(workspace.shown).toBe("legacy");
  });

  it("shows the connect card of a shell screen after a disconnect", async () => {
    const workspace = await start({ tabs: [{ serverId: "a", section: "overview" }], activeServerId: "a" });
    workspace.connect("a");
    await settle();
    await workspace.disconnect("a");
    expect(workspace.shown).toBe("connect");
    expect(sessionOf("a")).toBeNull();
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
    await settle();
    // Новая вкладка стоит на «Обзоре», а его показывает каркас.
    expect(commands.show).not.toHaveBeenCalled();
    expect(workspace.shown).toBe("screen");
    expect(sessionOf("b")?.state).toBe("connected");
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
