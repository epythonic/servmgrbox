/**
 * Защита серверов: исправления, автоматические обновления и программы со старыми
 * библиотеками. Всё принадлежит одному серверу и одному сеансу. Чужие процессы
 * читаются от root, а каждый sudo остаётся в журнале сервера, поэтому они
 * читаются при показе экрана и по просьбе, но не по расписанию.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { AutoUpdatesOutcome, OutdatedPrograms, SecurityState } from "@/shared/api/models";
import { cancelRead, reportOutcome, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError, type Judgement } from "@/shared/lib/operation-queue";
import { describeSecurityFailure } from "@/shared/lib/security-failure";
import { autoNotice } from "./security";

/** Экран одного сервера. Объект каждый раз новый. */
export interface SecurityView {
  /** Состояние последнего удачного чтения; `null` до первого. */
  state: SecurityState | null;
  readAt: number | null;
  error: unknown;
  /** Программы со старыми файлами; `null`, пока не прочитаны. */
  outdated: OutdatedPrograms | null;
  outdatedAt: number | null;
  outdatedError: unknown;
  readingOutdated: boolean;
  /** Настройка автоматических обновлений меняется. */
  acting: boolean;
  notice: Notice | null;
}

const empty: SecurityView = { state: null, readAt: null, error: null, outdated: null, outdatedAt: null, outdatedError: null, readingOutdated: false, acting: false, notice: null };

/** Ячейки чтений сервера. */
const slotOf = (serverId: string): string => `security:${serverId}`;
const outdatedSlotOf = (serverId: string): string => `outdated-programs:${serverId}`;

export const useSecurity = defineStore("security", () => {
  const views = shallowRef<ReadonlyMap<string, SecurityView>>(new Map());
  /** Серверы, экран которых сейчас на странице. */
  const watched = new Set<string>();
  /** Последнее чтение программ каждого сервера: новое вытесняет прежнее. */
  const turns = new Map<string, symbol>();

  /** Состояние экрана сервера. */
  function viewOf(serverId: string): SecurityView {
    return views.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния. После закрытия сеанса писать некуда. */
  function patch(serverId: string, change: Partial<SecurityView>): void {
    if (isConnected(serverId)) views.value = new Map(views.value).set(serverId, { ...viewOf(serverId), ...change });
  }

  /** Проверка «тот же ли сеанс открыт»; `null`, если сеанса нет. */
  function sessionCheck(serverId: string): (() => boolean) | null {
    const session = sessionOf(serverId);
    if (session?.state !== "connected") return null;
    const openedAt = session.connectedAt;
    return () => {
      const now = sessionOf(serverId);
      return now?.state === "connected" && now.connectedAt === openedAt;
    };
  }

  /** Читает состояние. Ошибку не бросает: она записывается рядом с прежним ответом. */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    try {
      const state = await runOperation<SecurityState>("get_security_state", { serverId }, { slot: slotOf(serverId), background });
      if (current()) patch(serverId, { state, readAt: Date.now(), error: null });
    } catch (error) {
      if (current() && !endSessionAfter(serverId, error) && !(error instanceof OperationCancelledError)) patch(serverId, { error });
    }
  }

  /**
   * Ищет программы со старыми файлами. Прежний ответ остаётся на экране вместе со
   * временем, когда его прочитали.
   */
  async function readOutdated(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    const turn = Symbol(serverId);
    turns.set(serverId, turn);
    patch(serverId, { readingOutdated: true });
    try {
      const outdated = await runOperation<OutdatedPrograms>("get_outdated_programs", { serverId }, { slot: outdatedSlotOf(serverId), background: true });
      if (current() && turns.get(serverId) === turn) patch(serverId, { outdated, outdatedAt: Date.now(), outdatedError: null, readingOutdated: false });
    } catch (error) {
      if (!current() || turns.get(serverId) !== turn || endSessionAfter(serverId, error)) return;
      patch(serverId, error instanceof OperationCancelledError ? { readingOutdated: false } : { outdatedError: error, readingOutdated: false });
    }
  }

  /** Показывает или убирает сообщение. */
  function setNotice(serverId: string, notice: Notice | null): void {
    patch(serverId, { notice });
  }

  /** Отказ словами: причина и слова сервера. */
  function failureNotice(error: unknown): Notice {
    const { t } = i18n.global;
    const failure = describeSecurityFailure(error);
    const told = failure.detail ? [failure.coded ? `${t("operations.serverMessage")}: ${failure.detail}` : failure.detail] : [];
    return { failed: true, text: failure.coded ? [t(failure.key), ...told] : told };
  }

  /**
   * Включает или выключает автоматические обновления один раз. Согласие спрашивает
   * экран. Итог относится к серверу, с которого начали, что бы ни открыли потом.
   */
  async function setAutoUpdates(serverId: string, enabled: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current || viewOf(serverId).acting) return;
    patch(serverId, { acting: true, notice: null });
    /** Записанное, но не подействовавшее — неудача и в списке операций. */
    const judge = (outcome: AutoUpdatesOutcome): Judgement | null => {
      const { failed, text } = autoNotice(enabled, outcome);
      return failed ? { outcome: outcome.status === "unknown" ? "interrupted" : "failed", message: text.join(" ") } : null;
    };
    try {
      const outcome = await runOperation<AutoUpdatesOutcome>("set_auto_updates", { serverId, enabled }, { judge });
      const notice = autoNotice(enabled, outcome);
      if (!current()) return;
      const { state } = viewOf(serverId);
      if (state && outcome.status === "read") patch(serverId, { state: { ...state, autoUpdates: outcome.autoUpdates } });
      if (watched.has(serverId)) setNotice(serverId, notice);
      // Неудачу список операций уже назвал; об успехе ушедшему с экрана говорит он же.
      else if (!notice.failed) reportOutcome({ serverId, message: notice.text.join(" "), failed: false });
    } catch (error) {
      if (!current()) return;
      const cancelled = error instanceof OperationCancelledError;
      setNotice(serverId, cancelled ? { failed: false, text: [i18n.global.t("security.auto.outcome.cancelled")] } : failureNotice(error));
    } finally {
      if (current()) patch(serverId, { acting: false });
    }
    if (current() && watched.has(serverId)) await read(serverId, true);
  }

  /** Экран на странице: чужие процессы читаются один раз на показ. */
  function enter(serverId: string): void {
    watched.add(serverId);
    void readOutdated(serverId);
  }

  /** Экран ушёл со страницы: идущие чтения бросаются, чтобы не задержать следующий. */
  function leave(serverId: string): void {
    watched.delete(serverId);
    turns.delete(serverId);
    cancelRead(slotOf(serverId));
    cancelRead(outdatedSlotOf(serverId));
    if (views.value.has(serverId)) patch(serverId, { readingOutdated: false });
  }

  // Сеанс закрыт: всё о сервере стирается.
  watch(
    () => [...views.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(views.value);
      for (const serverId of closed) {
        next.delete(serverId);
        turns.delete(serverId);
      }
      views.value = next;
    },
    { flush: "sync" },
  );

  return { viewOf, read, readOutdated, setNotice, setAutoUpdates, enter, leave };
});
