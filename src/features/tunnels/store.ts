/**
 * Туннели по серверам и их состояния. Состояние меняет бэкенд и сообщает о нём
 * событием, поэтому хранилище слушает всегда, а не только пока экран открыт:
 * иначе туннель, упавший, пока пользователь занят другим, упал бы молча.
 */
import { defineStore } from "pinia";
import { shallowRef, watch as follow } from "vue";
import type { TunnelConfig, TunnelReport, TunnelState } from "@/shared/api/models";
import { reportOutcome } from "@/shared/api/operations";
import { isConnected } from "@/shared/api/sessions";
import { listTunnels, onTunnelChanged, readTunnelStates } from "@/shared/api/tunnels";
import { i18n } from "@/shared/i18n";
import type { Notice } from "@/shared/lib/notice";
import { tunnelFailureText } from "@/shared/lib/tunnel-failure";
import { isActive, stopped, type TunnelTarget } from "./tunnels";

/** Экран одного сервера. Объект каждый раз новый. */
export interface TunnelsState {
  /** Сохранённые туннели; `null` до первого удачного чтения. */
  list: readonly TunnelConfig[] | null;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  query: string;
  selected: string | null;
  notice: Notice | null;
  /** Цель, для которой другой раздел попросил открыть форму. */
  proposal: TunnelTarget | null;
}

const empty: TunnelsState = { list: null, error: null, query: "", selected: null, notice: null, proposal: null };

export const useTunnels = defineStore("tunnels", () => {
  const states = shallowRef<ReadonlyMap<string, TunnelsState>>(new Map());
  /** Состояния туннелей всех серверов по идентификатору. */
  const reports = shallowRef<ReadonlyMap<string, TunnelReport>>(new Map());
  /** Туннели, которые сейчас останавливаются или удаляются. */
  const busy = shallowRef<ReadonlySet<string>>(new Set());
  /** Серверы, экран которых сейчас на странице. */
  const watched = new Set<string>();

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): TunnelsState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<TunnelsState>): void {
    states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
  }

  /** Состояние туннеля. */
  function tunnelState(id: string): TunnelState {
    return reports.value.get(id)?.state ?? stopped;
  }

  /**
   * Запоминает состояние, если оно новее известного: событие может обогнать
   * ответ команды. О туннеле, который остановился сам не на глазах у
   * пользователя, сообщает строка операций.
   */
  function apply(report: TunnelReport): void {
    const known = reports.value.get(report.id);
    if (known && known.revision >= report.revision) return;
    reports.value = new Map(reports.value).set(report.id, report);
    const { serverId, state } = report;
    if (state.status !== "failed" || known?.state.status === "failed" || watched.has(serverId)) return;
    const { t } = i18n.global;
    const name = stateOf(serverId).list?.find(({ id }) => id === report.id)?.name;
    const { title, detail } = tunnelFailureText(state.failure);
    const reason = detail ? `${title} ${t("tunnels.details.more")}: ${detail}` : title;
    reportOutcome({ serverId, failed: true, message: name ? t("tunnels.fell", { name, reason }) : reason });
  }

  /** Начинает слушать перемены. Вызывается один раз при запуске приложения. */
  async function watch(): Promise<void> {
    await onTunnelChanged(apply);
  }

  /** Читает туннели сервера и их состояния. Ошибку не бросает: она записывается рядом с прежним списком. */
  async function load(serverId: string): Promise<void> {
    try {
      const [list, found] = await Promise.all([listTunnels(serverId), readTunnelStates(serverId)]);
      patch(serverId, { list, error: null });
      found.forEach(apply);
    } catch (error) {
      patch(serverId, { error });
    }
  }

  /** Имена туннелей сервера, которые остановит отключение от него. */
  function activeOf(serverId: string): string[] {
    return [...reports.value.values()]
      .filter((report) => report.serverId === serverId && isActive(report.state))
      .map(({ id }) => stateOf(serverId).list?.find((tunnel) => tunnel.id === id)?.name ?? id);
  }

  /** Меняет то, что решает пользователь экрана. */
  function show(serverId: string, change: Partial<Pick<TunnelsState, "query" | "selected" | "notice">>): void {
    patch(serverId, change);
  }

  /** Запоминает цель, для которой экран откроет форму, когда появится. */
  function propose(serverId: string, proposal: TunnelTarget): void {
    patch(serverId, { proposal });
  }

  /** Отдаёт эту цель один раз. */
  function takeProposal(serverId: string): TunnelTarget | null {
    const { proposal } = stateOf(serverId);
    if (proposal) patch(serverId, { proposal: null });
    return proposal;
  }

  /** Отмечает туннель занятым или свободным. */
  function setBusy(id: string, value: boolean): void {
    const next = new Set(busy.value);
    if (value) next.add(id);
    else next.delete(id);
    busy.value = next;
  }

  /** Забывает удалённый туннель. */
  function forget(id: string): void {
    const next = new Map(reports.value);
    next.delete(id);
    reports.value = next;
  }

  /** Экран сервера на странице. */
  function enter(serverId: string): void {
    watched.add(serverId);
  }

  /** Экран сервера ушёл со страницы. */
  function leave(serverId: string): void {
    watched.delete(serverId);
  }

  // Сеанс закрыт: поиск, выбор и сообщения следующему не достаются. Список и
  // состояния остаются: туннель может пережить сеанс экрана, и его имя ещё
  // понадобится.
  follow(
    () => [...states.value.keys()].filter(isConnected),
    (connected, before) => {
      for (const serverId of before.filter((id) => !connected.includes(id))) patch(serverId, { ...empty, list: stateOf(serverId).list });
    },
    { flush: "sync" },
  );

  return { busy, stateOf, tunnelState, apply, watch, load, activeOf, show, propose, takeProposal, setBusy, forget, enter, leave };
});
