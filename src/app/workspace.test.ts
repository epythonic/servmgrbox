/** Проверки вкладок: восстановление, подключение только по просьбе, блокировка вопросом, терминал и журнал в нижней панели. */
import { createPinia, setActivePinia } from "pinia";
import { nextTick } from "vue";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useContainers } from "@/features/containers/store";
import { useFiles } from "@/features/files/store";
import { usePackages } from "@/features/packages/store";
import { useSummaries } from "@/features/problems/summaries";
import { useProcesses } from "@/features/processes/store";
import { useServers } from "@/features/servers/store";
import { useServices } from "@/features/services/store";
import { useTerminals } from "@/features/terminal/store";
import { useTunnels } from "@/features/tunnels/store";
import type { SavedSummary, ServerProfile, WorkspaceState } from "@/shared/api/models";
import { closeSession, openSession, sessionOf } from "@/shared/api/sessions";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { useDock } from "./dock";
import { mayChange } from "./leaving";
import { openQuestion, prompts, questionOpen } from "@/shared/lib/questions";
import { removeServer } from "./remove-server";
import type { Operation } from "@/shared/lib/operation-queue";
import { openConfirm } from "@/shared/ui/confirm";
import { useWorkspace } from "./workspace";

const backend = vi.hoisted(() => ({ getWorkspace: vi.fn(), saveWorkspace: vi.fn(), getServerSummaries: vi.fn<() => Promise<SavedSummary[]>>(() => Promise.resolve([])) }));
vi.mock("@/shared/api/backend", () => backend);
/** Бэкенд: отключение и удаление серверов. */
const core = vi.hoisted(() => ({ invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>() }));
vi.mock("@tauri-apps/api/core", () => core);
/** Операции серверов: тест сам говорит, какая работа не закончена. */
const queue = vi.hoisted(() => ({
  workOf: vi.fn<(serverId: string) => Operation[]>(() => []),
  dropQueuedOperations: vi.fn<(serverId: string) => void>(),
  /** Подключение сеанса: тест сам говорит, чем оно кончится. */
  runOperation: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
  cancelRead: vi.fn<(slot: string) => void>(),
  reportOutcome: vi.fn<(note: { message: string }) => void>(),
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
  return { id, name: id, host: "", username: "", port: 22, authMethod: "password", tags: [], notes: "", card: { responsible: "", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }, favorite: false, createdAt: "", updatedAt: "" };
}

/** Серверы, у которых попросили закрыть соединения. */
const disconnected = (): unknown[] => core.invoke.mock.calls.filter(([command]) => command === "disconnect_server").map(([, args]) => args?.serverId);

/** Ждёт, пока разойдутся обещания подключения и каркас их заметит. */
async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await nextTick();
}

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
    ["a", "b", "c"].forEach(closeSession);
    core.invoke.mockReset();
    core.invoke.mockResolvedValue(null);
    backend.saveWorkspace.mockResolvedValue(undefined);
    setActivePinia(createPinia());
    openQuestion.value = null;
    useServers().list = ["a", "b", "c"].map(server);
    useServers().ready = true;
  });

  // Вопросы и сеансы общие на все проверки: прежнее хранилище не должно на них отвечать.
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

  it("shows in the panel only the tabs of the chosen server", async () => {
    const workspace = await start(threeTabs);
    const dock = useDock();
    expect(dock.shown).toEqual([]);
    workspace.openSection("terminal");
    await settle();
    workspace.activate("a");
    expect([dock.shown.length, dock.elsewhere.length]).toEqual([0, 1]);
    workspace.openSection("logs");
    await settle();
    expect(dock.shown).toMatchObject([{ serverId: "a", kind: "logs" }]);
    workspace.activate(null);
    expect([dock.visible, dock.elsewhere.length]).toEqual([false, 2]);
    // Закрыта вкладка сервера: панель показывает вкладки соседнего.
    workspace.activate("a");
    await workspace.closeTab("a");
    expect(workspace.activeId).toBe("b");
    expect(dock.shown).toMatchObject([{ serverId: "b", kind: "terminal" }]);
  });

  it("leaves the shown server alone when a terminal of another one opens late", async () => {
    const workspace = await start(threeTabs);
    const dock = useDock();
    let connected: () => void = () => undefined;
    queue.runOperation.mockImplementationOnce((_command, args) => new Promise((resolve) => { connected = () => { resolve({ serverId: args?.serverId, connectedAt: "now", capabilities: {} }); }; }));
    workspace.openSection("terminal");
    workspace.activate("a");
    connected();
    await settle();
    expect([dock.visible, dock.elsewhere.length, dock.focusId]).toEqual([false, 1, null]);
    workspace.activate("b");
    expect([dock.visible, dock.active?.serverId, dock.focusId]).toEqual([true, "b", null]);
  });

  it("goes to a terminal of another server together with its tab, unless it may not leave", async () => {
    const workspace = await start(threeTabs);
    const dock = useDock();
    workspace.openSection("terminal");
    await settle();
    await workspace.openTerminal("b");
    const [first] = dock.tabs;
    dock.toggle();
    workspace.activate("a");
    const release = holdNavigation();
    workspace.openDockTab(first?.id ?? "");
    expect([workspace.activeId, dock.visible]).toEqual(["a", false]);
    release();
    workspace.openDockTab(first?.id ?? "");
    expect([workspace.activeId, dock.activeId, dock.visible, dock.focusId]).toEqual(["b", first?.id, true, first?.id]);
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
    expect(disconnected()).toEqual([]);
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
    void prompts.trustHostKey({ host: "b", port: 22, keyType: "", fingerprint: "" }, "b");
    expect(questionOpen.value).toBe(true);
    vi.clearAllMocks();
    workspace.openSection("cron");
    workspace.activate("a");
    workspace.connect("c");
    workspace.closeTab("b");
    workspace.disconnect("b");
    expect(workspace.active).toEqual({ serverId: "b", section: "files" });
    expect(workspace.tabs.length).toBe(3);
    expect(queue.runOperation).not.toHaveBeenCalled();
    expect(disconnected()).toEqual([]);
  });

  it("closes the connection together with the tab and shows the neighbour", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    await expect(workspace.closeTab("b")).resolves.toBe(true);
    expect(disconnected()).toContain("b");
    expect(workspace.activeId).toBe("c");
    await workspace.closeTab("c");
    await workspace.closeTab("a");
    expect(workspace.activeId).toBeNull();
    expect(disconnected()).toHaveLength(1);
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
    expect(disconnected()).toEqual([]);
    expect(queue.dropQueuedOperations).not.toHaveBeenCalled();

    const leaving = workspace.closeTab("b");
    await settle();
    openConfirm.value?.answer(true);
    await expect(leaving).resolves.toBe(true);
    expect(queue.dropQueuedOperations).toHaveBeenCalledWith("b");
    expect(disconnected()).toContain("b");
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
    expect(disconnected()).toContain("b");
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
    expect(disconnected()).toContain("b");
  });

  it("drops the queue of a server whose connection a saved change closed", async () => {
    const workspace = await start(threeTabs);
    workspace.serverSaved({ server: server("b"), invalidatedServerIds: ["b", "c"] }, false, false);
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
    // Список серверов изменился, пока показан экран: вкладка не закрывается.
    useServers().put({ ...server("c"), favorite: true });
    await nextTick();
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
    const asked = prompts.trustHostKey({ host: "b", port: 22, keyType: "", fingerprint: "" }, "b");
    expect(questionOpen.value).toBe(true);
    vi.clearAllMocks();
    workspace.openSection("files");
    workspace.activate("b");
    expect(workspace.active).toEqual({ serverId: "a", section: "overview" });
    expect(workspace.shown).toBe("screen");
    openQuestion.value?.answer(false);
    await expect(asked).resolves.toBe(false);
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

  it("does not reconnect to a server whose settings have changed", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    workspace.connect("c");
    await settle();
    vi.clearAllMocks();
    workspace.serverSaved({ server: { ...server("b"), host: "other" }, invalidatedServerIds: ["b"] }, false, false);
    workspace.activate("b");
    expect(workspace.shown).toBe("connect");
    expect(sessionOf("b")).toBeNull();
    expect(queue.runOperation).not.toHaveBeenCalled();
    // Имя и заметки соединений не касаются.
    workspace.serverSaved({ server: { ...server("c"), notes: "other" }, invalidatedServerIds: [] }, false, false);
    workspace.activate("c");
    expect(workspace.shown).toBe("screen");
  });

  it("connects again when a connected server is saved with a connection", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("b");
    await settle();
    workspace.serverSaved({ server: server("b"), invalidatedServerIds: ["b"] }, false, true);
    await settle();
    expect(workspace.shown).toBe("screen");
    expect(sessionOf("b")?.state).toBe("connected");
  });

  it("shows a new server without connecting and connects when asked to", async () => {
    const workspace = await start();
    workspace.serverSaved({ server: server("d"), invalidatedServerIds: [] }, true, false);
    expect(workspace.activeServer?.id).toBe("d");
    expect(queue.runOperation).not.toHaveBeenCalled();
    workspace.serverSaved({ server: server("b"), invalidatedServerIds: [] }, false, false);
    expect(workspace.tabs.length).toBe(1);
    workspace.serverSaved({ server: server("b"), invalidatedServerIds: [] }, false, true);
    await settle();
    expect(workspace.shown).toBe("screen");
    expect(sessionOf("b")?.state).toBe("connected");
  });

  it("forgets the summaries the backend erased together with an address", async () => {
    const summary = { readAt: 1, memoryPercent: 40, disk: null, load: null, cores: null, problems: 0, level: null };
    backend.getServerSummaries.mockResolvedValue(["a", "b", "c"].map((serverId) => ({ serverId, summary })));
    const workspace = await start();
    await useSummaries().load();
    /** Серверы, о которых ещё что-то известно. */
    const known = (): string[] => ["a", "b", "c"].filter((id) => useSummaries().shownOf(id));
    expect(known()).toEqual(["a", "b", "c"]);
    backend.getServerSummaries.mockResolvedValue([{ serverId: "a", summary }, { serverId: "c", summary }]);
    workspace.serverSaved({ server: { ...server("b"), host: "other" }, invalidatedServerIds: ["b"] }, false, false);
    await settle();
    expect(known()).toEqual(["a", "c"]);
    backend.getServerSummaries.mockResolvedValue([{ serverId: "a", summary }]);
    workspace.serverDeleted("c", { invalidatedServerIds: ["c"], secretsErased: true });
    await settle();
    expect(known()).toEqual(["a"]);
  });

  it("asks once about the work on every server a change would disconnect", async () => {
    await start(threeTabs);
    queue.workOf.mockImplementation((serverId) => (serverId === "b" ? [work("upload_path", "running", "site.tar")] : []));
    useTunnels().apply({ id: "db-tunnel", serverId: "a", revision: 1, state: { status: "running", since: 0, connections: 2, listens: null, narrowed: false, lastRefusal: null } });
    const asked = mayChange(["a", "b"]);
    await settle();
    const text = openConfirm.value?.text.join(" ") ?? "";
    expect(text).toContain("site.tar (b)");
    expect(text).toContain("db-tunnel (a)");
    openConfirm.value?.answer(false);
    await expect(asked).resolves.toBe(false);
    // Отказ ничего не отменил, а без работы вопроса нет.
    expect(queue.dropQueuedOperations).not.toHaveBeenCalled();
    // Согласие отменяет очередь сразу: пока сервер сохраняется, ждавшее действие
    // началось бы уже с новыми настройками.
    const agreed = mayChange(["a", "b"]);
    await settle();
    openConfirm.value?.answer(true);
    await expect(agreed).resolves.toBe(true);
    expect(queue.dropQueuedOperations.mock.calls).toEqual([["a"], ["b"]]);
    await expect(mayChange(["c"])).resolves.toBe(true);
    await expect(mayChange([])).resolves.toBe(true);
  });

  it("deletes a server after one question that names what goes with it", async () => {
    const workspace = await start(threeTabs);
    workspace.connect("c");
    workspace.connect("b");
    await settle();
    useServers().put({ ...server("a"), jumpHostId: "b" });
    queue.workOf.mockImplementation((serverId) => (serverId === "a" ? [{ ...work("upload_path", "running", "site.tar"), serverId }] : []));
    core.invoke.mockImplementation((command) => Promise.resolve({
      get_server_delete_effect: ["b", "a"],
      get_credential_status: { configured: true, unlocked: false },
      delete_server: { invalidatedServerIds: ["b", "a"], secretsErased: false },
    }[command] ?? null));
    const staying = removeServer("b");
    await settle();
    expect(openConfirm.value).toMatchObject({ danger: true });
    expect(openConfirm.value?.text).toHaveLength(5);
    expect(openConfirm.value?.text.join(" ")).toContain("site.tar (a)");
    openConfirm.value?.answer(false);
    await staying;
    expect(core.invoke).not.toHaveBeenCalledWith("delete_server", expect.anything());
    expect(queue.dropQueuedOperations).not.toHaveBeenCalled();
    const leaving = removeServer("b");
    await settle();
    openConfirm.value?.answer(true);
    await leaving;
    await nextTick();
    expect(core.invoke).toHaveBeenCalledWith("delete_server", { serverId: "b" });
    expect(workspace.tabs.map((tab) => tab.serverId)).toEqual(["a", "c"]);
    expect(useServers().find("a")?.jumpHostId).toBeUndefined();
    // Соседняя вкладка осталась подключённой.
    expect(workspace.activeId).toBe("c");
    expect(workspace.shown).toBe("screen");
  });

  it("reports a deletion that failed and keeps the server", async () => {
    const workspace = await start(threeTabs);
    core.invoke.mockImplementation((command) => (command === "delete_server"
      ? Promise.reject(Object.assign(new Error("refused"), { kind: "serverFailed", reason: "notWritten", field: null, detail: "disk full" }))
      : Promise.resolve(command === "get_credential_status" ? { configured: false, unlocked: false } : ["b"])));
    const removing = removeServer("b");
    await settle();
    openConfirm.value?.answer(true);
    await removing;
    // Очередь отменена до удаления, а не после его удачи.
    expect(queue.dropQueuedOperations).toHaveBeenCalledWith("b");
    expect(queue.reportOutcome.mock.calls[0]?.[0].message).toContain("disk full");
    expect(workspace.tabs).toHaveLength(3);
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
