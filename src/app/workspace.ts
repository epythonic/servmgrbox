/**
 * Вкладки серверов: какие открыты, какая выбрана и на каком разделе каждая.
 *
 * «Терминал» и «Журналы» — разделы без места: они открывают вкладку нижней
 * панели (`dock.ts`), а раздел вкладки сервера остаётся прежним. Пока открыт
 * вопрос старого кода, ни вкладка, ни раздел не меняются.
 */
import { defineStore } from "pinia";
import { computed, nextTick, ref, watch } from "vue";
import { useContainers } from "@/features/containers/store";
import { useFiles } from "@/features/files/store";
import { usePackages } from "@/features/packages/store";
import { useProcesses } from "@/features/processes/store";
import { useServices } from "@/features/services/store";
import { useTunnels } from "@/features/tunnels/store";
import { legacy, onConnectionClosed, onServerSaved, useLegacy } from "@/legacy/bridge";
import { getWorkspace, saveWorkspace } from "@/shared/api/backend";
import type { ServerProfile } from "@/shared/api/models";
import { navigationHeld } from "@/shared/lib/navigation-lock";
import { dropQueuedOperations, workOf } from "@/shared/api/operations";
import { openSession, sessionOf } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import { isRemoteCommand } from "@/shared/lib/operation-queue";
import { confirmAction } from "@/shared/ui/confirm";
import { createLatestSaver } from "@/shared/lib/latest-saver";
import { reportSaveFailure } from "@/shared/lib/save-failure";
import { defaultSection, isScreenId, isTool, type ScreenId, type SectionId, type SectionTarget, type ToolId } from "@/shared/sections";
import { useDock } from "./dock";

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
  const activeServer = computed<ServerProfile | null>(() => legacy.value.servers.find((server) => server.id === activeId.value) ?? null);

  /**
   * Запрещена ли навигация: открыт вопрос старого кода или окно экрана
   * каркаса с несохранённым или незавершённым.
   */
  function locked(): boolean {
    return legacy.value.dialogOpen || navigationHeld.value;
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
    // Причина сбоя относится к серверу, с которого уходят: над другим она вводит в заблуждение.
    if (serverId !== activeId.value && legacy.value.error) useLegacy().dismissError();
    const tab = tabs.value.find((item) => item.serverId === serverId);
    const target = section ?? tab?.section ?? defaultSection;
    const connected = serverId !== null && opened.value.has(serverId);
    // Цель запоминается до показа: экран прочитает уже её, а не то, на чём его оставили.
    if (connected && inside) prepareScreen(serverId, inside);
    // Чем кончится подключение, видно по сеансу.
    if (connected) void openSession(serverId).catch(() => undefined);
    if (tab) tab.section = target;
    activeId.value = tab ? tab.serverId : null;
    dock.uncover();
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
    else if (!locked()) dock.uncover();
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
      dock.uncover();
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
    if (legacy.value.dialogOpen) return;
    setOpened(serverId, true);
    try {
      await openSession(serverId);
    } catch {
      dock.uncover();
      return;
    }
    if (opened.value.has(serverId)) dock.add(serverId, "terminal");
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

  /**
   * Спрашивает, можно ли расстаться с сервером, на котором есть действия или
   * передачи, туннели или программы в терминалах. После согласия ожидающие
   * операции отменяются как не начатые, а идущая доходит до конца на своём
   * соединении: обрывать её нельзя.
   * `false` — пользователь остался.
   */
  async function leaveWork(serverId: string, confirmLabel: string): Promise<boolean> {
    // Ответ терминалов идёт до двух секунд, и за это время могли начать новое
    // действие: остальное смотрят после него.
    const programs = await dock.losses((view) => view.serverId === serverId);
    const work = workOf(serverId);
    // Отключение остановит туннели, а ими могут пользоваться другие программы.
    const tunnels = useTunnels().activeOf(serverId);
    if (!work.length && !tunnels.length && !programs.length) return true;
    const { t } = i18n.global;
    const names = (state: "running" | "queued"): string => work
      .filter((operation) => operation.state === state)
      .map(({ command, subject }) => {
        const name = isRemoteCommand(command) ? t(`operations.names.${command}`) : command;
        return subject ? `${name} · ${subject}` : name;
      })
      .join(", ");
    const [running, queued] = [names("running"), names("queued")];
    const agreed = await confirmAction({
      title: t(work.length || programs.length ? "operations.confirmLeave.title" : "operations.confirmLeave.tunnelsTitle", { server: activeServerName(serverId) }),
      text: [
        ...(running ? [t("operations.confirmLeave.running", { names: running })] : []),
        ...(queued ? [t("operations.confirmLeave.queued", { names: queued })] : []),
        ...(tunnels.length ? [t("operations.confirmLeave.tunnels", { names: tunnels.join(", ") }, tunnels.length)] : []),
        ...programs,
        ...(work.length ? [t("operations.confirmLeave.text")] : []),
      ],
      confirmLabel,
      cancelLabel: t("operations.confirmLeave.stay"),
    });
    if (agreed) dropQueuedOperations(serverId);
    return agreed;
  }

  /** Имя сервера для вопроса. */
  function activeServerName(serverId: string): string {
    return legacy.value.servers.find((server) => server.id === serverId)?.name ?? serverId;
  }

  /** Закрывает вкладку вместе с подключением, терминалами и журналами сервера. `false` — вкладка осталась. */
  async function closeTab(serverId: string): Promise<boolean> {
    if (locked()) return false;
    if (!(await leaveWork(serverId, i18n.global.t("operations.confirmLeave.closeTab")))) return false;
    // Пока пользователь отвечал, могло открыться окно старого кода.
    if (locked()) return false;
    const wasOpened = opened.value.has(serverId);
    dock.closeServer(serverId);
    removeTab(serverId);
    setOpened(serverId, false);
    // Сеанс экрана мог закрыться сам, а туннели пережили его: без вкладки их
    // некому было бы остановить.
    if (wasOpened || useTunnels().activeOf(serverId).length) void useLegacy().disconnect(serverId);
    return true;
  }

  /** Отключает сервер, оставляя его вкладку; терминалы и журналы закрываются. */
  async function disconnect(serverId: string): Promise<void> {
    if (locked()) return;
    if (!(await leaveWork(serverId, i18n.global.t("operations.confirmLeave.disconnect"))) || locked()) return;
    setOpened(serverId, false);
    dock.closeServer(serverId);
    void useLegacy().disconnect(serverId);
  }

  /** Ставит вкладку на другое место. */
  function moveTab(serverId: string, position: number): void {
    const index = tabs.value.findIndex((tab) => tab.serverId === serverId);
    const target = Math.max(0, Math.min(tabs.value.length - 1, position));
    if (index < 0 || index === target) return;
    const [tab] = tabs.value.splice(index, 1);
    if (tab) tabs.value.splice(target, 0, tab);
  }

  /** Убирает вкладки серверов, которых больше нет: сервер удаляют в старом коде. */
  function follow(): void {
    if (!legacy.value.ready) return;
    for (const { serverId } of [...tabs.value]) {
      if (legacy.value.servers.some((server) => server.id === serverId)) continue;
      setOpened(serverId, false);
      dock.closeServer(serverId);
      removeTab(serverId);
    }
  }

  const save = createLatestSaver(saveWorkspace, reportSaveFailure);
  watch(legacy, () => { if (restored.value) follow(); });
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
   * после загрузки старого кода.
   */
  async function restore(): Promise<void> {
    const stored = await getWorkspace();
    tabs.value = stored.tabs.map(({ serverId, section }) => ({ serverId, section: isScreenId(section) ? section : defaultSection }));
    activeId.value = tabs.value.some((tab) => tab.serverId === stored.activeServerId) ? stored.activeServerId : null;
    onServerSaved(({ serverId, created, connect: wanted }) => {
      if (wanted) connect(serverId);
      else if (created) openTab(serverId);
    });
    // Подключение закрыто: сервер изменили, сменили мастер-пароль или убрали
    // промежуточный сервер. Снова подключаться без просьбы нельзя.
    // Ожидающие операции этого сервера открыли бы подключение заново, поэтому они не начнутся.
    onConnectionClosed((serverId) => {
      setOpened(serverId, false);
      dropQueuedOperations(serverId);
    });
    // Прочитанное состояние не нужно тут же записывать обратно.
    await nextTick();
    restored.value = true;
  }

  return { tabs, activeId, active, activeServer, shown, restored, openTab, connect, activate, openSection, openTool, openTerminal, closeTab, disconnect, moveTab, restore };
});
