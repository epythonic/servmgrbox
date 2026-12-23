/**
 * Вкладки серверов: какие открыты, какая выбрана и на каком разделе каждая.
 *
 * Каркас — хозяин вкладок, старый код только показывает раздел, который ему
 * назвали. Поэтому любой переход сначала согласуется с ним: пока открыт
 * вопрос, ни вкладка, ни раздел не меняются.
 */
import { defineStore } from "pinia";
import { computed, nextTick, ref, watch } from "vue";
import { legacy, onConnectionClosed, onServerSaved, useLegacy } from "@/legacy/bridge";
import { getWorkspace, saveWorkspace } from "@/shared/api/backend";
import type { ServerProfile } from "@/shared/api/models";
import { createLatestSaver } from "@/shared/lib/latest-saver";
import { reportSaveFailure } from "@/shared/lib/save-failure";
import { defaultSection, isSectionId, type SectionId } from "@/shared/sections";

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
  /** Показан ли сейчас старый экран, а не экран каркаса. */
  const showsLegacy = computed(() => activeId.value !== null && opened.value.has(activeId.value));
  /** Сервер выбранной вкладки. */
  const activeServer = computed<ServerProfile | null>(() => legacy.value.servers.find((server) => server.id === activeId.value) ?? null);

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
   * открытым вопросом: тогда не меняется ничего.
   */
  function go(serverId: string | null, section?: SectionId): boolean {
    if (legacy.value.dialogOpen) return false;
    // Причина сбоя относится к серверу, с которого уходят: над другим она вводит в заблуждение.
    if (serverId !== activeId.value && legacy.value.error) useLegacy().dismissError();
    const tab = tabs.value.find((item) => item.serverId === serverId);
    const target = section ?? tab?.section ?? defaultSection;
    const shown = serverId !== null && opened.value.has(serverId) ? useLegacy().show(serverId, target) : useLegacy().hide();
    if (!shown) return false;
    if (tab) tab.section = target;
    activeId.value = tab ? tab.serverId : null;
    return true;
  }

  /** Открывает вкладку сервера, если её ещё нет, и переходит на неё без подключения. */
  function openTab(serverId: string): boolean {
    if (legacy.value.dialogOpen) return false;
    if (!tabs.value.some((tab) => tab.serverId === serverId)) tabs.value.push({ serverId, section: defaultSection });
    return go(serverId);
  }

  /** Открывает сервер и подключается к нему: пользователь выбрал его сам. */
  function connect(serverId: string): void {
    if (legacy.value.dialogOpen) return;
    setOpened(serverId, true);
    openTab(serverId);
  }

  /** Переходит на вкладку, не подключаясь; `null` показывает список серверов. */
  function activate(serverId: string | null): void {
    if (serverId !== activeId.value) go(serverId);
  }

  /** Открывает раздел на выбранной вкладке. Повторный выбор перечитывает раздел. */
  function openSection(section: SectionId): void {
    if (activeId.value !== null) go(activeId.value, section);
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

  /** Закрывает вкладку вместе с подключением и терминалами сервера. */
  function closeTab(serverId: string): void {
    if (legacy.value.dialogOpen) return;
    const wasOpened = opened.value.has(serverId);
    removeTab(serverId);
    setOpened(serverId, false);
    if (wasOpened) void useLegacy().disconnect(serverId);
  }

  /** Отключает сервер, оставляя вкладку. */
  function disconnect(serverId: string): void {
    if (legacy.value.dialogOpen) return;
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
      // Старый код сам ушёл с сервера: подключение, которое там было, больше не годится.
      if (activeId.value !== null) setOpened(activeId.value, false);
      return;
    }
    if (location.serverId !== activeId.value || !showsLegacy.value) useLegacy().hide();
    else if (active.value) active.value.section = location.section;
  }

  const save = createLatestSaver(saveWorkspace, reportSaveFailure);
  watch(legacy, () => { if (restored.value) follow(); });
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
    onConnectionClosed((serverId) => { setOpened(serverId, false); });
    // Прочитанное состояние не нужно тут же записывать обратно.
    await nextTick();
    restored.value = true;
  }

  return { tabs, activeId, active, activeServer, showsLegacy, restored, openTab, connect, activate, openSection, closeTab, disconnect, moveTab, restore };
});
