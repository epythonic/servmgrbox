/**
 * Нижняя панель: вкладки терминалов и журналов, какая из них выбрана и сколько
 * места панель занимает. Что внутри вкладки, знают разделы `terminal` и `logs`;
 * по идентификатору вкладки они находят своё.
 *
 * Видны вкладки только одного сервера — того, чья вкладка выбрана сверху:
 * команда, набранная не на том сервере, стоит дорого. Остальные продолжают
 * работать. Чей сейчас показ, говорит `workspace.ts` через `show`.
 */
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { sameSource, sourceName, sourceOf } from "@/features/logs/sources";
import { useLogs } from "@/features/logs/store";
import { useSettings } from "@/features/settings/store";
import { useTerminals, type TerminalView } from "@/features/terminal/store";
import { useServers } from "@/features/servers/store";
import { i18n } from "@/shared/i18n";
import type { SectionTarget, ToolId } from "@/shared/sections";
import { confirmAction } from "@/shared/ui/confirm";

/** Вкладка панели. */
export interface DockTab {
  id: string;
  serverId: string;
  kind: ToolId;
}

/** Как показана панель: свёрнута, под разделом или на всю рабочую область. */
export type DockMode = "collapsed" | "normal" | "maximized";

/** Наименьшая высота панели и обычная, пока её не меняли, точек. */
export const minDockHeight = 160;
const defaultDockHeight = 300;

export const useDock = defineStore("dock", () => {
  const servers = useServers();
  const settings = useSettings();
  const terminals = useTerminals();
  const logs = useLogs();

  /** Вкладки всех серверов. */
  const tabs = ref<DockTab[]>([]);
  /** Чьи вкладки показаны; `null` — открыт список серверов, и панели нет. */
  const serverId = ref<string | null>(null);
  /** Вкладки всех серверов в порядке выбора, недавние в конце. Сюда попадает каждая открытая. */
  const recent = ref<string[]>([]);
  /** Вид панели по серверам. Нет записи — панель под разделом. */
  const modes = ref<ReadonlyMap<string, DockMode>>(new Map());
  /** Терминал, который попросили показать: он заберёт ввод, когда станет виден. */
  const focusId = ref<string | null>(null);

  /** Вкладки показанного сервера. */
  const shown = computed(() => tabs.value.filter((tab) => tab.serverId === serverId.value));
  /** Вкладки, которые работают на остальных серверах. */
  const elsewhere = computed(() => tabs.value.filter((tab) => tab.serverId !== serverId.value));
  const activeId = computed(() => recent.value.filter((id) => shown.value.some((tab) => tab.id === id)).at(-1) ?? null);
  const active = computed(() => shown.value.find((tab) => tab.id === activeId.value) ?? null);
  const mode = computed<DockMode>(() => modes.value.get(serverId.value ?? "") ?? "normal");
  /** Видно ли содержимое панели. */
  const visible = computed(() => shown.value.length > 0 && mode.value !== "collapsed");
  /** Желаемая высота; сколько есть места на самом деле, решает раскладка. */
  const height = computed({
    get: () => settings.dockHeight ?? defaultDockHeight,
    set: (value) => { settings.dockHeight = Math.round(Math.max(minDockHeight, value)); },
  });

  /** Меняет вид панели сервера. */
  function setMode(owner: string, value: DockMode): void {
    modes.value = new Map(modes.value).set(owner, value);
  }

  /** Показывает вкладки другого сервера. Ввод при этом в терминал не переходит: о нём не просили. */
  function show(next: string | null): void {
    if (next !== serverId.value) focusId.value = null;
    serverId.value = next;
  }

  /**
   * Выбирает вкладку у её сервера и раскрывает его панель. Если показан другой
   * сервер, на экране ничего не меняется.
   */
  function select(id: string): void {
    const chosen = tabs.value.find((tab) => tab.id === id);
    if (!chosen) return;
    recent.value = [...recent.value.filter((item) => item !== id), id];
    if (modes.value.get(chosen.serverId) === "collapsed") setMode(chosen.serverId, "normal");
    askFocus(chosen);
  }

  /**
   * Просит отдать ввод этой вкладке; журналу он не нужен. Вкладка сервера, который
   * не показан, ничего не меняет: просьба о видимом терминале остаётся в силе.
   */
  function askFocus(tab: DockTab | null): void {
    if (tab && tab.serverId !== serverId.value) return;
    focusId.value = tab?.kind === "terminal" ? tab.id : null;
  }

  /** Терминал забрал ввод: просьба выполнена. */
  function focused(id: string): void {
    if (focusId.value === id) focusId.value = null;
  }

  /** Вкладка этого сервера, на которую смотрели последней. */
  function lastOf(serverId: string, kind: ToolId): DockTab | null {
    const own = tabs.value.filter((tab) => tab.serverId === serverId && tab.kind === kind);
    return own.sort((one, other) => recent.value.indexOf(other.id) - recent.value.indexOf(one.id))[0] ?? null;
  }

  /** Вкладка, которая уже показывает то, о чём просят. Просьба без цели — о последней вкладке сервера. */
  function existing(serverId: string, kind: ToolId, target?: SectionTarget): DockTab | null {
    if (!target) return lastOf(serverId, kind);
    const source = sourceOf(target);
    if (!source) return null;
    return tabs.value.find((tab) => {
      const view = logs.viewOf(tab.id);
      return view !== null && tab.serverId === serverId && sameSource(view.source, source);
    }) ?? null;
  }

  /** Открывает новую вкладку у этого сервера, даже если показан уже другой. К серверу уже должны быть подключены. */
  function add(serverId: string, kind: ToolId, target?: SectionTarget): void {
    const id = crypto.randomUUID();
    if (kind === "logs") logs.add(id, serverId, (target && sourceOf(target)) ?? { kind: "system" });
    else if (target?.kind === "terminal") terminals.add(id, { serverId, title: target.title, command: target.command, once: target.once ?? false });
    else terminals.add(id, { serverId, title: null, command: null, once: false });
    tabs.value.push({ id, serverId, kind });
    select(id);
  }

  /** Имя сервера, как в его вкладке. */
  function serverName(serverId: string): string {
    return servers.nameOf(serverId);
  }

  /** Имя вкладки без сервера. */
  function titleOf({ id, kind }: DockTab): string {
    const { t } = i18n.global;
    if (kind === "logs") {
      const view = logs.viewOf(id);
      return view ? sourceName(view.source) : "";
    }
    const view = terminals.viewOf(id);
    if (!view) return "";
    if (view.title !== null) return view.title;
    return view.number > 1 ? t("dock.numbered", { number: view.number }) : t("sections.terminal");
  }

  /** Сколько вкладок этого вида у сервера. */
  function countOf(serverId: string, kind: ToolId): number {
    return tabs.value.filter((tab) => tab.serverId === serverId && tab.kind === kind).length;
  }

  /** Убирает вкладки вместе с тем, что в них идёт, ни о чём не спрашивая. */
  function drop(wanted: (tab: DockTab) => boolean): void {
    const closing = tabs.value.filter(wanted);
    if (!closing.length) return;
    for (const { id, kind } of closing) (kind === "logs" ? logs : terminals).close(id);
    tabs.value = tabs.value.filter((tab) => !closing.includes(tab));
    recent.value = recent.value.filter((id) => tabs.value.some((tab) => tab.id === id));
    // Без вкладок панели нет, и следующая откроется под разделом.
    modes.value = new Map([...modes.value].filter(([owner]) => tabs.value.some((tab) => tab.serverId === owner)));
  }

  /**
   * Абзацы вопроса о программах, которые оборвёт закрытие этих терминалов. Пусто,
   * если в них ничего не работает. Серверы названы: терминалы могут быть с разных.
   */
  async function losses(wanted: (view: TerminalView) => boolean): Promise<string[]> {
    const { t } = i18n.global;
    const busy = await terminals.busy(wanted);
    const programs = busy.flatMap(({ program, serverId }) => (program === null ? [] : [`${program} (${serverName(serverId)})`]));
    const unknown = [...new Set(busy.filter(({ program }) => program === null).map(({ serverId }) => serverName(serverId)))];
    return [
      ...(programs.length ? [t("dock.losses.programs", { names: programs.join(", ") }, programs.length)] : []),
      ...(unknown.length ? [t("dock.losses.unknown", { names: unknown.join(", ") }, unknown.length)] : []),
    ];
  }

  /** Вкладки, о закрытии которых уже спрашивают: второй щелчок не должен задать вопрос ещё раз. */
  const asking = new Set<string>();

  /** Закрывает вкладку; о работающей в терминале программе сначала спрашивает. */
  async function close(id: string): Promise<void> {
    if (asking.has(id)) return;
    asking.add(id);
    try {
      const { t } = i18n.global;
      const text = await losses((view) => view.id === id);
      const agreed = !text.length || await confirmAction({ title: t("dock.confirmClose.title"), text, confirmLabel: t("dock.confirmClose.confirm"), cancelLabel: t("dock.confirmClose.stay") });
      if (agreed) drop((tab) => tab.id === id);
    } finally {
      asking.delete(id);
    }
  }

  /** Убирает вкладки сервера: от него отключились или его удалили. О программах спрашивают раньше. */
  function closeServer(serverId: string): void {
    drop((tab) => tab.serverId === serverId);
  }

  /** Сворачивает панель показанного сервера или возвращает её вместе с вводом. */
  function toggle(): void {
    if (!active.value) return;
    const raise = mode.value === "collapsed";
    setMode(active.value.serverId, raise ? "normal" : "collapsed");
    askFocus(raise ? active.value : null);
  }

  /** Разворачивает панель на всю рабочую область или возвращает прежнюю высоту. */
  function toggleMaximized(): void {
    if (active.value) setMode(active.value.serverId, mode.value === "maximized" ? "normal" : "maximized");
  }

  /** Возвращает на экран раздел этого сервера, если панель занимала его место: пользователь перешёл туда сам. */
  function uncover(owner: string | null): void {
    if (owner !== null && modes.value.get(owner) === "maximized") setMode(owner, "normal");
  }

  return { tabs, shown, elsewhere, activeId, active, mode, visible, height, focusId, show, focused, select, existing, add, serverName, titleOf, countOf, losses, close, closeServer, toggle, toggleMaximized, uncover };
});
