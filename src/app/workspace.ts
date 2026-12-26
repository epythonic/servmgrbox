/**
 * Вкладки серверов: какие открыты, какая выбрана и на каком разделе каждая.
 *
 * Каркас — хозяин вкладок. Раздел показывает либо экран каркаса из реестра
 * (`screens.ts`), либо старый код, которому раздел называют. Любой переход
 * сначала согласуется со старым кодом: пока открыт вопрос, ни вкладка, ни
 * раздел не меняются.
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
import { defaultSection, isSectionId, type SectionId, type SectionTarget } from "@/shared/sections";
import { screenOf } from "./screens";

/**
 * Что показано в рабочей области:
 *
 * - `servers` — список серверов;
 * - `connect` — карточка сервера с кнопкой «Подключиться»;
 * - `connecting` — раздел покажет каркас, а сеанс сервера ещё открывается;
 * - `screen` — экран каркаса;
 * - `legacy` — старый экран.
 */
export type Shown = "servers" | "connect" | "connecting" | "screen" | "legacy";

/** Вкладка сервера и раздел, на котором она стоит. */
export interface ServerTab {
  serverId: string;
  section: SectionId;
}

export const useWorkspace = defineStore("workspace", () => {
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
    if (!screenOf(active.value.section)) return "legacy";
    return sessionOf(active.value.serverId)?.state === "connected" ? "screen" : "connecting";
  });
  /** Показан ли сейчас старый экран. */
  const showsLegacy = computed(() => shown.value === "legacy");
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
  function go(serverId: string | null, section?: SectionId, inside?: SectionTarget): boolean {
    if (locked()) return false;
    // Причина сбоя относится к серверу, с которого уходят: над другим она вводит в заблуждение.
    if (serverId !== activeId.value && legacy.value.error) useLegacy().dismissError();
    const tab = tabs.value.find((item) => item.serverId === serverId);
    const target = section ?? tab?.section ?? defaultSection;
    const connected = serverId !== null && opened.value.has(serverId);
    // Раздел из реестра показывает каркас: старый код убирает свой экран.
    const byLegacy = connected && !screenOf(target);
    const agreed = byLegacy ? useLegacy().show(serverId, target, inside) : useLegacy().hide();
    if (!agreed) return false;
    // Цель запоминается до показа: экран прочитает уже её, а не то, на чём его оставили.
    if (connected && inside) prepareScreen(serverId, inside);
    // Старый экран открывает сеанс сам, перед чтением. Экрану каркаса его
    // открывает каркас; чем кончится подключение, видно по сеансу.
    if (connected && !byLegacy) void openSession(serverId).catch(() => undefined);
    if (tab) tab.section = target;
    activeId.value = tab ? tab.serverId : null;
    return true;
  }

  /** Готовит экран каркаса к показу цели. Цели старых разделов уходят через мост. */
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
  }

  /**
   * Открывает раздел на выбранной вкладке. Повторный выбор перечитывает раздел.
   * Если переход запрещён, пропадает и цель внутри раздела.
   */
  function openSection(section: SectionId, inside?: SectionTarget): void {
    if (activeId.value !== null) go(activeId.value, section, inside);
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
   * передачи. После согласия ожидающие операции отменяются как не начатые, а
   * идущая доходит до конца на своём соединении: обрывать её нельзя.
   * `false` — пользователь остался.
   */
  async function leaveWork(serverId: string, confirmLabel: string): Promise<boolean> {
    const work = workOf(serverId);
    // Отключение остановит туннели, а ими могут пользоваться другие программы.
    const tunnels = useTunnels().activeOf(serverId);
    if (!work.length && !tunnels.length) return true;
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
      title: t(work.length ? "operations.confirmLeave.title" : "operations.confirmLeave.tunnelsTitle", { server: activeServerName(serverId) }),
      text: [
        ...(running ? [t("operations.confirmLeave.running", { names: running })] : []),
        ...(queued ? [t("operations.confirmLeave.queued", { names: queued })] : []),
        ...(tunnels.length ? [t("operations.confirmLeave.tunnels", { names: tunnels.join(", ") }, tunnels.length)] : []),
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

  /** Закрывает вкладку вместе с подключением и терминалами сервера. `false` — вкладка осталась. */
  async function closeTab(serverId: string): Promise<boolean> {
    if (locked()) return false;
    if (!(await leaveWork(serverId, i18n.global.t("operations.confirmLeave.closeTab")))) return false;
    // Пока пользователь отвечал, могло открыться окно старого кода.
    if (locked()) return false;
    const wasOpened = opened.value.has(serverId);
    removeTab(serverId);
    setOpened(serverId, false);
    // Сеанс экрана мог закрыться сам, а туннели пережили его: без вкладки их
    // некому было бы остановить.
    if (wasOpened || useTunnels().activeOf(serverId).length) void useLegacy().disconnect(serverId);
    return true;
  }

  /** Отключает сервер, оставляя вкладку. */
  async function disconnect(serverId: string): Promise<void> {
    if (locked()) return;
    if (!(await leaveWork(serverId, i18n.global.t("operations.confirmLeave.disconnect"))) || locked()) return;
    setOpened(serverId, false);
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

  /** Подстраивает вкладки под то, что произошло внутри старого кода. */
  function follow(): void {
    if (!legacy.value.ready) return;
    const { servers } = legacy.value;
    for (const { serverId } of [...tabs.value]) {
      if (servers.some((server) => server.id === serverId)) continue;
      setOpened(serverId, false);
      removeTab(serverId);
    }
    // Читается заново: закрытая вкладка могла показать соседнюю, и старый экран уже другой.
    const { location } = legacy.value;
    if (!location) {
      // Старый код сам ушёл с сервера: подключение, которое там было, больше
      // не годится. У раздела каркаса старого экрана нет и быть не должно.
      if (active.value && !screenOf(active.value.section)) setOpened(active.value.serverId, false);
      return;
    }
    if (location.serverId !== activeId.value || !showsLegacy.value) useLegacy().hide();
    else if (active.value) active.value.section = location.section;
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
    tabs.value = stored.tabs.map(({ serverId, section }) => ({ serverId, section: isSectionId(section) ? section : defaultSection }));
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

  return { tabs, activeId, active, activeServer, shown, showsLegacy, restored, openTab, connect, activate, openSection, closeTab, disconnect, moveTab, restore };
});
