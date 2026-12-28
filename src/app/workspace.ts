/**
 * Вкладки серверов: какие открыты, какая выбрана и на каком разделе каждая.
 *
 * «Терминал» и «Журналы» — разделы без места: они открывают вкладку нижней
 * панели (`dock.ts`), а раздел вкладки сервера остаётся прежним. Пока открыт
 * вопрос операции, ни вкладка, ни раздел не меняются.
 */
import { defineStore } from "pinia";
import { computed, nextTick, ref, watch } from "vue";
import { useContainers } from "@/features/containers/store";
import { useFiles } from "@/features/files/store";
import { usePackages } from "@/features/packages/store";
import { useInventory } from "@/features/inventory/store";
import { useMessages } from "@/features/problems/message-store";
import { useSummaries } from "@/features/problems/summaries";
import { useProcesses } from "@/features/processes/store";
import { useServices } from "@/features/services/store";
import { useTunnels } from "@/features/tunnels/store";
import { useServers } from "@/features/servers/store";
import { useKeySwitch } from "@/features/ssh-keys/switch-store";
import { getWorkspace, saveWorkspace } from "@/shared/api/backend";
import type { ServerDeleteResult, ServerProfile, ServerSaveResult } from "@/shared/api/models";
import { navigationHeld } from "@/shared/lib/navigation-lock";
import { dropQueuedOperations, reportOutcome } from "@/shared/api/operations";
import { closeSession, disconnectSession, openSession, sessionOf } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import { errorText } from "@/shared/lib/error-text";
import { createLatestSaver } from "@/shared/lib/latest-saver";
import { reportSaveFailure } from "@/shared/lib/save-failure";
import { defaultSection, isScreenId, isTool, type ScreenId, type SectionId, type SectionTarget, type ToolId } from "@/shared/sections";
import { useDock } from "./dock";
import { mayLeave } from "./leaving";
import { questionOpen } from "@/shared/lib/questions";

/**
 * Что показано в рабочей области:
 *
 * - `servers` — список серверов;
 * - `connect` — карточка сервера с кнопкой «Подключиться»;
 * - `connecting` — сеанс сервера ещё открывается;
 * - `screen` — экран раздела.
 */
export type Shown = "servers" | "connect" | "connecting" | "screen";

/** Вкладка сервера и раздел, на котором она стоит. */
export interface ServerTab {
  serverId: string;
  section: ScreenId;
}

export const useWorkspace = defineStore("workspace", () => {
  const dock = useDock();
  const servers = useServers();
  const tabs = ref<ServerTab[]>([]);
  /** Сервер выбранной вкладки; `null` — показан список серверов. */
  const activeId = ref<string | null>(null);
  /**
   * Серверы, к которым пользователь попросил подключиться после запуска. На
   * вкладке остальных показана кнопка «Подключиться».
   */
  const opened = ref<ReadonlySet<string>>(new Set());
  /** Вкладки прошлого запуска прочитаны. До этого следить и сохранять нечего. */
  const restored = ref(false);

  const active = computed(() => tabs.value.find((tab) => tab.serverId === activeId.value) ?? null);
  /** Что показано в рабочей области. */
  const shown = computed<Shown>(() => {
    if (!active.value) return "servers";
    if (!opened.value.has(active.value.serverId)) return "connect";
    return sessionOf(active.value.serverId)?.state === "connected" ? "screen" : "connecting";
  });
  /** Сервер выбранной вкладки. */
  const activeServer = computed<ServerProfile | null>(() => servers.find(activeId.value));

  /**
   * Запрещена ли навигация: открыт вопрос операции или окно с несохранённым
   * или незавершённым.
   */
  function locked(): boolean {
    return questionOpen.value || navigationHeld.value;
  }

  /** Добавляет или убирает сервер из числа открытых. */
  function setOpened(serverId: string, value: boolean): void {
    if (opened.value.has(serverId) === value) return;
    const next = new Set(opened.value);
    if (value) next.add(serverId);
    else next.delete(serverId);
    opened.value = next;
  }

  /**
   * Показывает вкладку и раздел. Возвращает `false`, если переход запрещён
   * открытым вопросом: тогда не меняется ничего. `inside` — что открыть внутри
   * раздела.
   */
  function go(serverId: string | null, section?: ScreenId, inside?: SectionTarget): boolean {
    if (locked()) return false;
    const tab = tabs.value.find((item) => item.serverId === serverId);
    const target = section ?? tab?.section ?? defaultSection;
    const connected = serverId !== null && opened.value.has(serverId);
    // Цель запоминается до показа: экран прочитает уже её, а не то, на чём его оставили.
    if (connected && inside) prepareScreen(serverId, inside);
    // Чем кончится подключение, видно по сеансу.
    if (connected) void openSession(serverId).catch(() => undefined);
    if (tab) tab.section = target;
    activeId.value = tab ? tab.serverId : null;
    dock.uncover(activeId.value);
    return true;
  }

  /** Готовит экран к показу цели. */
  function prepareScreen(serverId: string, inside: SectionTarget): void {
    if (inside.kind === "folder") useFiles().prepare(serverId, inside.path, inside.entry);
    else if (inside.kind === "containers") {
      useContainers().setFilter(serverId, "all");
      useContainers().search(serverId, "containers", inside.query);
    } else if (inside.kind === "services") {
      useServices().setFilter(serverId, "all");
      useServices().search(serverId, inside.query);
    } else if (inside.kind === "processes") useProcesses().show(serverId, { query: inside.query });
    else if (inside.kind === "tunnel") useTunnels().propose(serverId, { host: inside.host, port: inside.port });
    else if (inside.kind === "packageChange") usePackages().propose(serverId, inside.change);
  }

  /** Открывает вкладку сервера, если её ещё нет, и переходит на неё без подключения. */
  function openTab(serverId: string): boolean {
    if (locked()) return false;
    if (!tabs.value.some((tab) => tab.serverId === serverId)) tabs.value.push({ serverId, section: defaultSection });
    return go(serverId);
  }

  /** Открывает сервер и подключается к нему: пользователь выбрал его сам. */
  function connect(serverId: string): void {
    if (locked()) return;
    setOpened(serverId, true);
    openTab(serverId);
  }

  /** Переходит на вкладку, не подключаясь; `null` показывает список серверов. */
  function activate(serverId: string | null): void {
    if (serverId !== activeId.value) go(serverId);
    else if (!locked()) dock.uncover(serverId);
  }

  /**
   * Открывает раздел на выбранной вкладке, а терминал и журнал — в нижней
   * панели. Повторный выбор перечитывает раздел. Если переход запрещён, пропадает
   * и цель внутри раздела.
   */
  function openSection(section: SectionId, inside?: SectionTarget): void {
    if (activeId.value === null) return;
    if (isTool(section)) void openTool(activeId.value, section, inside);
    else go(activeId.value, section, inside);
  }

  /**
   * Переходит к разделу другого сервера: туда ведут список проблем и сообщения.
   * Без раздела остаётся тот, что был. Сервер, у которого вкладки нет, получает её,
   * но подключается к нему сам пользователь.
   */
  function openOn(serverId: string, section: ScreenId | null, inside?: SectionTarget): void {
    if (servers.find(serverId) && openTab(serverId) && section) go(serverId, section, inside);
  }

  /**
   * Открывает окно перехода на SSH-ключ над разделом ключей. К серверу сначала
   * подключаются: не вышло — окна нет, а причину показывает карточка сервера.
   */
  async function switchToKey(serverId: string): Promise<void> {
    if (locked()) return;
    setOpened(serverId, true);
    go(serverId, "ssh-keys");
    try {
      await openSession(serverId);
    } catch {
      return;
    }
    // Пока шло подключение, могли уйти на другой сервер или в другой раздел.
    if (!locked() && active.value?.serverId === serverId && active.value.section === "ssh-keys") useKeySwitch().open(serverId);
  }

  /**
   * Показывает терминал или журнал сервера в нижней панели. Просьба без цели
   * возвращает к последней такой вкладке. К серверу сначала подключаются: не
   * вышло — вкладки нет, а причину показывает карточка сервера.
   */
  async function openTool(serverId: string, tool: ToolId, target?: SectionTarget): Promise<void> {
    if (locked()) return;
    const known = dock.existing(serverId, tool, target);
    if (known) {
      dock.select(known.id);
      return;
    }
    setOpened(serverId, true);
    try {
      await openSession(serverId);
    } catch {
      // Причину показывает карточка сервера: панель не должна её заслонять.
      dock.uncover(serverId);
      return;
    }
    // Пока шло подключение, вкладку сервера могли закрыть, а от него — отключиться.
    if (!opened.value.has(serverId)) return;
    // Нетерпеливый второй щелчок ждал того же подключения.
    const already = dock.existing(serverId, tool, target);
    if (already) dock.select(already.id);
    else dock.add(serverId, tool, target);
  }

  /** Открывает ещё один терминал на сервере: из панели, рядом с открытым окном экрана тоже. */
  async function openTerminal(serverId: string): Promise<void> {
    if (questionOpen.value) return;
    setOpened(serverId, true);
    try {
      await openSession(serverId);
    } catch {
      dock.uncover(serverId);
      return;
    }
    if (opened.value.has(serverId)) dock.add(serverId, "terminal");
  }

  /**
   * Переходит к терминалу или журналу другого сервера: сначала на вкладку
   * сервера, потом на вкладку панели. Если переход запрещён, не меняется ничего.
   */
  function openDockTab(id: string): void {
    const target = dock.tabs.find((tab) => tab.id === id);
    if (target && tabs.value.some((tab) => tab.serverId === target.serverId) && go(target.serverId)) dock.select(id);
  }

  /** Убирает вкладку и показывает соседнюю, если убрана выбранная. */
  function removeTab(serverId: string): void {
    const index = tabs.value.findIndex((tab) => tab.serverId === serverId);
    if (index < 0) return;
    tabs.value.splice(index, 1);
    if (activeId.value !== serverId) return;
    const neighbour = tabs.value[Math.min(index, tabs.value.length - 1)]?.serverId ?? null;
    if (!go(neighbour)) activeId.value = null;
  }

  /** Спрашивает о незаконченной работе сервера; после согласия то, что ждёт очереди, не начнётся. */
  async function leaveWork(serverId: string, confirmLabel: string): Promise<boolean> {
    const agreed = await mayLeave(serverId, confirmLabel);
    if (agreed) dropQueuedOperations(serverId);
    return agreed;
  }

  /** Просит бэкенд закрыть соединения сервера. Сбой попадает в список операций: спрашивать о нём некого. */
  async function closeConnections(serverId: string): Promise<void> {
    try {
      await disconnectSession(serverId);
    } catch (error) {
      reportOutcome({ serverId, message: errorText(error), failed: true });
    }
  }

  /**
   * Соединения сервера закрыл бэкенд: сервер изменили или убрали промежуточный.
   * Снова подключаться без просьбы нельзя, а ожидающие операции подключились бы
   * сами, поэтому они не начнутся.
   */
  function connectionClosed(serverId: string): void {
    closeSession(serverId);
    setOpened(serverId, false);
    dropQueuedOperations(serverId);
  }

  /**
   * Сервер сохранён в форме. Новый получает вкладку, а подключаются к нему,
   * только если об этом просили.
   */
  function serverSaved(result: ServerSaveResult, created: boolean, wanted: boolean): void {
    servers.put(result.server);
    result.invalidatedServerIds.forEach(connectionClosed);
    // Вместе с адресом бэкенд стёр сводки, описи и сообщения, а каких серверов это коснулось, знает он.
    void useSummaries().load();
    void useMessages().refresh();
    void useInventory().load();
    if (wanted) connect(result.server.id);
    else if (created) openTab(result.server.id);
  }

  /** Сервер удалён: его вкладка закроется, а соединений у тех, кто ходил через него, больше нет. */
  function serverDeleted(serverId: string, result: ServerDeleteResult): void {
    result.invalidatedServerIds.forEach(connectionClosed);
    servers.drop(serverId);
    void useSummaries().load();
    void useMessages().refresh();
    void useInventory().load();
  }

  /** Закрывает вкладку вместе с подключением, терминалами и журналами сервера. `false` — вкладка осталась. */
  async function closeTab(serverId: string): Promise<boolean> {
    if (locked()) return false;
    if (!(await leaveWork(serverId, i18n.global.t("operations.confirmLeave.closeTab")))) return false;
    // Пока пользователь отвечал, мог прийти вопрос операции.
    if (locked()) return false;
    const wasOpened = opened.value.has(serverId);
    dock.closeServer(serverId);
    removeTab(serverId);
    setOpened(serverId, false);
    // Сеанс экрана мог закрыться сам, а туннели пережили его: без вкладки их
    // некому было бы остановить.
    if (wasOpened || useTunnels().activeOf(serverId).length) void closeConnections(serverId);
    return true;
  }

  /** Отключает сервер, оставляя его вкладку; терминалы и журналы закрываются. */
  async function disconnect(serverId: string): Promise<void> {
    if (locked()) return;
    if (!(await leaveWork(serverId, i18n.global.t("operations.confirmLeave.disconnect"))) || locked()) return;
    setOpened(serverId, false);
    dock.closeServer(serverId);
    void closeConnections(serverId);
  }

  /** Ставит вкладку на другое место. */
  function moveTab(serverId: string, position: number): void {
    const index = tabs.value.findIndex((tab) => tab.serverId === serverId);
    const target = Math.max(0, Math.min(tabs.value.length - 1, position));
    if (index < 0 || index === target) return;
    const [tab] = tabs.value.splice(index, 1);
    if (tab) tabs.value.splice(target, 0, tab);
  }

  /** Убирает вкладки серверов, которых больше нет. */
  function follow(): void {
    if (!servers.ready) return;
    for (const { serverId } of [...tabs.value]) {
      if (servers.find(serverId)) continue;
      setOpened(serverId, false);
      dock.closeServer(serverId);
      removeTab(serverId);
    }
  }

  // Сразу, а не к следующему кадру: терминал прежнего сервера не должен остаться
  // под новой вкладкой ни на миг.
  watch(activeId, dock.show, { immediate: true, flush: "sync" });
  const save = createLatestSaver(saveWorkspace, reportSaveFailure);
  watch(() => servers.list, () => { if (restored.value) follow(); });
  // Открытый сервер — это сервер, сеанс которого открыт или открывается. Сбой
  // подключения и отказ пользователя снимают отметку «открыт», даже если он
  // уже на другой вкладке: вернувшись, он увидит карточку с причиной, а новая
  // попытка начнётся только по его просьбе.
  watch(
    () => [...opened.value].filter((serverId) => {
      const session = sessionOf(serverId);
      return !session || session.state === "failed";
    }),
    (closed) => { for (const serverId of closed) setOpened(serverId, false); },
  );
  watch(
    () => ({ tabs: tabs.value.map((tab) => ({ ...tab })), activeServerId: activeId.value }),
    (state, before) => { if (restored.value && JSON.stringify(state) !== JSON.stringify(before)) save(state); },
  );

  /**
   * Возвращает вкладки прошлого запуска. Подключений при этом нет. Вызывается
   * после чтения списка серверов.
   */
  async function restore(): Promise<void> {
    const stored = await getWorkspace();
    tabs.value = stored.tabs.map(({ serverId, section }) => ({ serverId, section: isScreenId(section) ? section : defaultSection }));
    activeId.value = tabs.value.some((tab) => tab.serverId === stored.activeServerId) ? stored.activeServerId : null;
    // Прочитанное состояние не нужно тут же записывать обратно.
    await nextTick();
    restored.value = true;
  }

  return { tabs, activeId, active, activeServer, shown, restored, openTab, connect, activate, openSection, openOn, openTool, openTerminal, switchToKey, openDockTab, closeTab, disconnect, serverSaved, serverDeleted, moveTab, restore };
});
