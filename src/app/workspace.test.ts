/** Проверки вкладок: восстановление, подключение только по просьбе, блокировка вопросом, терминал и журнал в нижней панели. */
import { createPinia, setActivePinia } from "pinia";
import { nextTick } from "vue";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { connectLegacy, legacy, publish, reportConnectionClosed, reportServerSaved, type LegacyCommands, type LegacyState } from "@/legacy/bridge";
import { useContainers } from "@/features/containers/store";
import { useFiles } from "@/features/files/store";
import { usePackages } from "@/features/packages/store";
import { useProcesses } from "@/features/processes/store";
import { useServices } from "@/features/services/store";
import { useTerminals } from "@/features/terminal/store";
import { useTunnels } from "@/features/tunnels/store";
import type { ServerProfile, WorkspaceState } from "@/shared/api/models";
import { closeAllSessions, closeSession, openSession, sessionOf } from "@/shared/api/sessions";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { useDock } from "./dock";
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
/** Терминалы: тест сам говорит, что в них работает. */
const terminals = vi.hoisted(() => ({
  startTerminal: vi.fn(() => Promise.resolve({ sessionId: "", serverId: "" })),
  readTerminalJob: vi.fn<() => Promise<{ state: string; name?: string }>>(() => Promise.resolve({ state: "idle" })),
  closeTerminal: vi.fn(), sendInput: vi.fn(), resizeTerminal: vi.fn(), confirmOutput: vi.fn(), onTerminalOutput: vi.fn(), onTerminalClosed: vi.fn(),
}));
vi.mock("@/shared/api/terminals", () => terminals);
vi.mock("@/shared/api/logs", () => ({ startLogStream: vi.fn(() => new Promise(() => undefined)), closeLogStream: vi.fn(), confirmLogOutput: vi.fn(), onLogOutput: vi.fn(), onLogClosed: vi.fn() }));
vi.mock("@/shared/api/window", () => ({ setZoom: vi.fn(() => Promise.resolve()) }));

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

/** Окна старого кода; подключение он закрывает, как настоящий. */
const commands = {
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
    publish({ ready: true, error: "", servers: ["a", "b", "c"].map(server), dialogOpen: false });
  });

  // Мост общий на все проверки: прежнее хранилище не должно на него отвечать.
  afterEach(() => { current?.$dispose(); });

  it("restores the tabs without connecting", async () => {
    const workspace = await start(threeTabs);
    // «Журналы» прежняя версия сохраняла на вкладке; теперь это панель, а вкладка встаёт на обзор.
    expect(workspace.tabs.map((tab) => tab.section)).toEqual(["overview", "files", "overview"]);
    expect(workspace.activeId).toBe("b");
    workspace.activate("c");
    workspace.openSection("disk");
    expect(workspace.active).toEqual({ serverId: "c", section: "disk" });
    expect(workspace.shown).toBe("connect");
    expect(queue.runOperation).not.toHaveBeenCalled();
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
    expect(workspace.active?.section).toBe("files");
    expect(workspace.shown).toBe("connecting");
    await settle();
    expect(workspace.shown).toBe("screen");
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
  });

  it("opens a terminal and a log in the panel and keeps the section", async () => {
    const workspace = await start(threeTabs);
    const dock = useDock();
    workspace.connect("a");
    workspace.openSection("services");
    workspace.openSection("terminal");
    await settle();
    expect(workspace.active).toEqual({ serverId: "a", section: "services" });
    expect(dock.tabs).toMatchObject([{ serverId: "a", kind: "terminal" }]);
    // Повторная просьба возвращает к тому же терминалу и раскрывает панель.
    dock.toggle();
    workspace.openSection("terminal");
    await settle();
    expect([dock.tabs.length, dock.mode]).toEqual([1, "normal"]);
    workspace.openSection("logs", { kind: "logs", container: "web" });
    await settle();
    workspace.openSection("logs", { kind: "serviceLogs", service: "ssh.service" });
    await settle();
    workspace.openSection("logs", { kind: "logs", container: "web" });
    await settle();
    expect(dock.tabs.map(dock.titleOf)).toHaveLength(3);
    expect(dock.active && dock.titleOf(dock.active)).toBe("web");
    expect(workspace.active?.section).toBe("services");
  });

  it("does not open the panel while it may not leave", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("a");
    const release = holdNavigation();
    workspace.openSection("terminal", { kind: "terminal", command: "exec docker", title: "web" });
    await settle();
    expect(useDock().tabs).toEqual([]);
    release();
    workspace.openSection("terminal");
    await settle();
    expect(useDock().tabs).toHaveLength(1);
  });

  it("connects for a terminal, and leaves no tab in the panel when that fails", async () => {
    const workspace = await start(threeTabs);
    const dock = useDock();
    queue.runOperation.mockRejectedValueOnce({ kind: "connectionFailed", step: "timeout" });
    workspace.openSection("terminal");
    expect(workspace.shown).toBe("connecting");
    await settle();
    expect(workspace.shown).toBe("connect");
    expect(sessionOf("b")?.state).toBe("failed");
    expect(dock.tabs).toEqual([]);
    workspace.openSection("terminal");
    await settle();
    expect(dock.tabs).toHaveLength(1);
    expect(workspace.shown).toBe("screen");
  });

  it("opens one terminal for two impatient clicks, and none for a tab closed meanwhile", async () => {
    const workspace = await start(threeTabs);
    const dock = useDock();
    let connected: () => void = () => undefined;
    const slowly = (_command: string, args?: Record<string, unknown>) => new Promise((resolve) => { connected = () => { resolve({ serverId: args?.serverId, connectedAt: "now", capabilities: {} }); }; });
    queue.runOperation.mockImplementationOnce(slowly);
    workspace.openSection("terminal");
    workspace.openSection("terminal");
    connected();
    await settle();
    expect(dock.tabs).toHaveLength(1);
    // Кнопка панели ждёт подключения, а вкладку сервера тем временем закрыли.
    queue.runOperation.mockImplementationOnce(slowly);
    const opening = workspace.openTerminal("c");
    workspace.activate("c");
    await workspace.closeTab("c");
    connected();
    await opening;
    expect(dock.tabs).toHaveLength(1);
  });

  it("shows the section the user goes to when the panel covers it", async () => {
    const workspace = await start(threeTabs);
    const dock = useDock();
    workspace.openSection("terminal");
    await settle();
    dock.toggleMaximized();
    // Другая вкладка панели остаётся на всю область: раздел никто не просил.
    workspace.openSection("logs");
    await settle();
    expect(dock.mode).toBe("maximized");
    workspace.openSection("cron");
    expect(dock.mode).toBe("normal");
    dock.toggleMaximized();
    workspace.activate(workspace.activeId);
    expect(dock.mode).toBe("normal");
  });

  it("asks about work that began while the terminals were answering", async () => {
    const workspace = await start(threeTabs);
    workspace.openSection("terminal");
    await settle();
    const [tab] = useDock().tabs;
    await useTerminals().start(tab?.id ?? "", 80, 24);
    let answer: () => void = () => undefined;
    terminals.readTerminalJob.mockImplementationOnce(() => new Promise((resolve) => { answer = () => { resolve({ state: "idle" }); }; }));
    const leaving = workspace.disconnect(tab?.serverId ?? "");
    queue.workOf.mockReturnValue([work("run_package_change", "running")]);
    answer();
    await settle();
    expect(openConfirm.value?.text.join(" ")).toContain("Changing packages");
    openConfirm.value?.answer(false);
    await leaving;
    expect(useDock().tabs).toHaveLength(1);
  });

  it("closes the panel tabs of one server with its tab, and asks about a running program", async () => {
    const workspace = await start(threeTabs);
    const dock = useDock();
    workspace.openSection("logs");
    await settle();
    workspace.activate("a");
    workspace.openSection("terminal", { kind: "terminal", command: "vim x", title: "vim" });
    await settle();
    const [, terminal] = dock.tabs;
    await useTerminals().start(terminal?.id ?? "", 80, 24);
    const staying = workspace.closeTab("a");
    await settle();
    expect(openConfirm.value?.text.join(" ")).toContain("vim");
    openConfirm.value?.answer(false);
    await expect(staying).resolves.toBe(false);
    expect(dock.tabs).toHaveLength(2);
    const leaving = workspace.closeTab("a");
    await settle();
    openConfirm.value?.answer(true);
    await expect(leaving).resolves.toBe(true);
    expect(dock.tabs).toMatchObject([{ serverId: "b", kind: "logs" }]);
    expect(terminals.closeTerminal).toHaveBeenCalledTimes(1);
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
    expect(queue.runOperation).not.toHaveBeenCalled();
    expect(commands.disconnect).not.toHaveBeenCalled();
    release();
    workspace.activate("b");
    expect(workspace.active?.serverId).toBe("b");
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
    workspace.openSection("packages", { kind: "packageChange", change: { kind: "upgradeSecurity" } });
    expect(usePackages().takeProposed("a")).toEqual({ kind: "upgradeSecurity" });
    workspace.openSection("processes", { kind: "processes", query: "4120" });
    expect(useProcesses().stateOf("a").query).toBe("4120");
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
    expect(queue.runOperation).not.toHaveBeenCalled();
    expect(commands.disconnect).not.toHaveBeenCalled();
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
    await settle();
    expect(queue.workOf).toHaveBeenCalledWith("b");
    expect(openConfirm.value?.title).toContain("b");
    expect(openConfirm.value?.text.join(" ")).toContain("site.tar");
    openConfirm.value?.answer(false);
    await expect(staying).resolves.toBe(false);
    expect(workspace.tabs.length).toBe(3);
    expect(commands.disconnect).not.toHaveBeenCalled();
    expect(queue.dropQueuedOperations).not.toHaveBeenCalled();

    const leaving = workspace.closeTab("b");
    await settle();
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
    await settle();
    expect(openConfirm.value?.text).toHaveLength(1);
    expect(openConfirm.value?.text[0]).toContain("db-tunnel");
    expect(openConfirm.value?.title).not.toMatch(/unfinished|незавершённая/u);
    openConfirm.value?.answer(false);
    await expect(staying).resolves.toBe(false);
    // Сеанс экрана закрылся сам, а туннель жив: вкладка забирает его с собой.
    closeSession("b");
    await nextTick();
    const leaving = workspace.closeTab("b");
    await settle();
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
    await settle();
    openConfirm.value?.answer(false);
    await staying;
    expect(workspace.shown).toBe("screen");
    const leaving = workspace.disconnect("b");
    await settle();
    openConfirm.value?.answer(true);
    await leaving;
    expect(workspace.shown).toBe("connect");
    expect(queue.dropQueuedOperations).toHaveBeenCalledWith("b");
    expect(commands.disconnect).toHaveBeenCalledWith("b");
  });

  it("drops the queue of a server whose connection the old code closed", async () => {
    await start(threeTabs);
    reportConnectionClosed("c");
    expect(queue.dropQueuedOperations).toHaveBeenCalledWith("c");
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
    expect(workspace.shown).toBe("connect");
    expect(queue.runOperation).not.toHaveBeenCalled();
    // Сервер соседней вкладки это не затронуло.
    workspace.activate("c");
    expect(workspace.shown).toBe("screen");
    // Новая попытка — только по просьбе.
    workspace.connect("b");
    await settle();
    expect(workspace.shown).toBe("screen");
  });

  it("keeps the connection on the way from one section to another", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("a");
    expect(workspace.shown).toBe("connecting");
    await settle();
    const connects = queue.runOperation.mock.calls.length;
    workspace.openSection("files");
    workspace.openSection("overview");
    await settle();
    expect(workspace.shown).toBe("screen");
    expect(queue.runOperation.mock.calls.length).toBe(connects);
    // Старый код что-то сообщил, пока показан экран: вкладка не закрывается.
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
    await update({ dialogOpen: false });
    workspace.openSection("files");
    expect(workspace.active?.section).toBe("files");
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
    expect(workspace.shown).toBe("connect");
    expect(queue.runOperation).not.toHaveBeenCalled();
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
    closeSession("b");
    reportConnectionClosed("b");
    reportServerSaved({ serverId: "b", created: false, connect: true });
    await settle();
    expect(workspace.shown).toBe("screen");
    expect(sessionOf("b")?.state).toBe("connected");
  });

  it("keeps the neighbour connected when the server of the shown tab is deleted", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("c");
    workspace.connect("b");
    await settle();
    await update({ servers: ["a", "c"].map(server) });
    expect(workspace.activeId).toBe("c");
    expect(workspace.shown).toBe("screen");
  });

  it("shows a new server without connecting and connects after a test", async () => {
    const workspace = await start();
    reportServerSaved({ serverId: "a", created: true, connect: false });
    expect(workspace.activeId).toBe("a");
    expect(queue.runOperation).not.toHaveBeenCalled();
    reportServerSaved({ serverId: "b", created: false, connect: false });
    expect(workspace.tabs.length).toBe(1);
    reportServerSaved({ serverId: "b", created: false, connect: true });
    await settle();
    expect(workspace.shown).toBe("screen");
    expect(sessionOf("b")?.state).toBe("connected");
  });

  it("moves tabs and saves the result", async () => {
    const workspace = await start(threeTabs);
    workspace.moveTab("a", 2);
    expect(workspace.tabs.map((tab) => tab.serverId)).toEqual(["b", "c", "a"]);
    workspace.moveTab("a", 99);
    await nextTick();
    expect(backend.saveWorkspace).toHaveBeenLastCalledWith({ tabs: [{ serverId: "b", section: "files" }, { serverId: "c", section: "overview" }, { serverId: "a", section: "overview" }], activeServerId: "b" });
  });
});
