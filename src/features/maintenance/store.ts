/**
 * Перезагрузка и выключение по серверам: что назначено, проверка доступа и
 * ожидание сервера. Всё принадлежит одному серверу и одному сеансу. Ожидание
 * идёт и тогда, когда открыт другой раздел или сервер.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { AccessForecast, BootSign, PowerKind, PowerOutcome, PowerPlan, PowerRequest, PowerState } from "@/shared/api/models";
import { cancelRead, runOperation, workOf } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import { connectionFailureOf } from "@/shared/lib/connection-failure";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError, type Judgement } from "@/shared/lib/operation-queue";
import { describePowerFailure } from "@/shared/lib/power-failure";
import { isNewBoot, planOf, probePeriodMs, rejectedPauseMs, rejectedRetries, secondsLeft, waitLimitMs } from "./maintenance";

/** Сервер ушёл в перезагрузку или выключается. */
export interface Departure {
  kind: PowerKind;
  /** Загрузка до ухода: по ней узнаётся новая. */
  boot: BootSign;
  since: number;
  /** `late` — за срок сервер не вернулся, `stopped` — пользователь перестал ждать. */
  phase: "waiting" | "late" | "stopped" | "off";
  /** Идёт проверка, о которой попросил пользователь. */
  checking: boolean;
  /** Последняя такая проверка: ошибка подключения как есть. */
  silence: unknown;
  /** Она же: ответила прежняя загрузка. Сервер мог и не уйти, и тогда к нему можно вернуться. */
  same: boolean;
}

/** Проверка, вернётся ли доступ. */
export interface ForecastState {
  reading: boolean;
  value: AccessForecast | null;
  error: unknown;
}

/** Экран одного сервера. Объект каждый раз новый. */
export interface PowerView {
  /** Состояние последнего удачного чтения; `null` до первого. */
  power: PowerState | null;
  readAt: number | null;
  error: unknown;
  forecast: ForecastState;
  /** Команда ушла на сервер, ответа ещё нет. */
  acting: boolean;
  departure: Departure | null;
  notice: Notice | null;
}

const noForecast: ForecastState = { reading: false, value: null, error: null };
const empty: PowerView = { power: null, readAt: null, error: null, forecast: noForecast, acting: false, departure: null, notice: null };

/** Ячейки чтений сервера. */
const slotOf = (serverId: string): string => `power:${serverId}`;
const probeSlotOf = (serverId: string): string => `power-probe:${serverId}`;
/** Ждёт столько миллисекунд. */
const pause = (delayMs: number): Promise<void> => new Promise((resolve) => { setTimeout(resolve, delayMs); });
/** Отклонил ли сервер вход. */
const isRejected = (error: unknown): boolean => connectionFailureOf(error)?.step === "authentication";
/** Не принимает ли сервер на время соединений с этого компьютера. Вход при этом не пробовали, и пауза пройдёт сама. */
const isPenalized = (error: unknown): boolean => connectionFailureOf(error)?.step === "penalized";

/** Чем назвать неизвестный исход в списке операций. */
function judge(answer: PowerOutcome): Judgement | null {
  return answer.outcome === "unknown" ? { outcome: "interrupted", message: i18n.global.t("maintenance.power.outcome.unknown") } : null;
}

export const usePower = defineStore("power", () => {
  const views = shallowRef<ReadonlyMap<string, PowerView>>(new Map());

  /** Состояние экрана сервера. */
  function viewOf(serverId: string): PowerView {
    return views.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. После закрытия сеанса писать некуда. */
  function patch(serverId: string, change: Partial<PowerView>): void {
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

  /** Итог словами; у отказа рядом стоят слова сервера. */
  function say(serverId: string, text: readonly string[], failed: boolean): void {
    patch(serverId, { notice: { text, failed } });
  }

  /** Показывает отказ или ошибку действия. */
  function sayFailure(serverId: string, error: unknown): void {
    const { t } = i18n.global;
    const failure = describePowerFailure(error);
    if (!failure.coded) say(serverId, [failure.detail], true);
    else say(serverId, [t(failure.key), ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : [])], true);
  }

  /** Принимает прочитанное состояние. Новая загрузка значит, что сервер успел вернуться между чтениями. */
  function adopt(serverId: string, power: PowerState): void {
    const before = viewOf(serverId).power;
    patch(serverId, { power, readAt: Date.now(), error: null });
    if (before && isNewBoot(before.boot, power.boot)) say(serverId, [i18n.global.t("maintenance.power.outcome.returned")], false);
  }

  /**
   * Читает состояние. Ошибку не бросает: она записывается рядом с прежним
   * ответом. Пока сервер перезагружается или выключен, читать нечего.
   */
  async function read(serverId: string, background: boolean): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current || viewOf(serverId).departure) return;
    try {
      const power = await runOperation<PowerState>("get_power_state", { serverId }, { slot: slotOf(serverId), background });
      if (current()) adopt(serverId, power);
    } catch (error) {
      if (!current()) return;
      // Срок наступил, и связь пропала: это назначенное, а не сбой.
      const due = error instanceof OperationCancelledError ? null : dueKind(serverId);
      if (due) depart(serverId, due);
      else if (!endSessionAfter(serverId, error) && !(error instanceof OperationCancelledError)) patch(serverId, { error });
    }
  }

  /** Вид назначенного, срок которого наступил; `null`, если такого нет. */
  function dueKind(serverId: string): PowerKind | null {
    const { power, readAt } = viewOf(serverId);
    const plan = power && planOf(power);
    if (!power || !plan?.kind || !readAt) return null;
    return secondsLeft(plan, power, readAt, Date.now()) <= 0 ? plan.kind : null;
  }

  /** Проверяет, вернётся ли доступ после перезагрузки. */
  async function readForecast(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current) return;
    const asked: ForecastState = { reading: true, value: null, error: null };
    patch(serverId, { forecast: asked });
    /** Ждут ли ещё этого ответа, а не ответа на вопрос, заданный позже. */
    const wanted = (): boolean => current() && viewOf(serverId).forecast === asked;
    try {
      const value = await runOperation<AccessForecast>("check_access_after_reboot", { serverId }, { slot: `forecast:${serverId}` });
      if (wanted()) patch(serverId, { forecast: { reading: false, value, error: null } });
    } catch (error) {
      // Отменённую проверку предлагают повторить: без ответа согласиться нельзя.
      if (wanted()) patch(serverId, { forecast: { ...noForecast, error: error instanceof OperationCancelledError ? null : error } });
    }
  }

  /**
   * Назначает или сразу начинает перезагрузку или выключение. Немедленное не
   * уходит, пока приложение делает на сервере что-то ещё: из очереди оно
   * сработало бы, когда о нём забыли.
   */
  async function change(serverId: string, request: PowerRequest): Promise<void> {
    const current = sessionCheck(serverId);
    const before = viewOf(serverId);
    if (!current || !before.power || before.acting || (request.minutes === null && workOf(serverId).length)) return;
    const { boot } = before.power;
    const { t } = i18n.global;
    patch(serverId, { acting: true, notice: null });
    try {
      const answer = await runOperation<PowerOutcome>("change_power", { serverId, request }, { judge });
      if (!current()) return;
      if (answer.outcome === "started") {
        depart(serverId, request.kind, boot);
        return;
      }
      if (answer.outcome === "planned") {
        adopt(serverId, answer.state);
        say(serverId, [t(`maintenance.power.outcome.${request.kind}`)], false);
        return;
      }
      say(serverId, [t("maintenance.power.outcome.unknown"), ...(answer.detail ? [answer.detail] : [])], true);
    } catch (error) {
      if (current() && !(error instanceof OperationCancelledError)) sayFailure(serverId, error);
    } finally {
      if (current()) patch(serverId, { acting: false });
    }
    if (current()) await read(serverId, true);
  }

  /** Отменяет назначенное, которое было показано. */
  async function cancelPlan(serverId: string, plan: PowerPlan): Promise<void> {
    const current = sessionCheck(serverId);
    if (!current || viewOf(serverId).acting) return;
    patch(serverId, { acting: true, notice: null });
    try {
      const power = await runOperation<PowerState>("cancel_power", { serverId, plan });
      if (!current()) return;
      adopt(serverId, power);
      say(serverId, [i18n.global.t("maintenance.power.outcome.cancelled")], false);
      return;
    } catch (error) {
      if (current() && !(error instanceof OperationCancelledError)) sayFailure(serverId, error);
    } finally {
      if (current()) patch(serverId, { acting: false });
    }
    if (current()) await read(serverId, true);
  }

  /** Сервер уходит: чтения прекращаются, а перезагруженный ожидается. */
  function depart(serverId: string, kind: PowerKind, boot = viewOf(serverId).power?.boot): void {
    if (!boot) return;
    cancelRead(slotOf(serverId));
    patch(serverId, { departure: { kind, boot, since: Date.now(), phase: "off", checking: false, silence: null, same: false }, error: null, notice: null });
    if (kind === "reboot") waitForReturn(serverId);
  }

  /** Меняет часть ухода, если сервер ещё не вернулся. */
  function patchDeparture(serverId: string, change: Partial<Departure>): void {
    const { departure } = viewOf(serverId);
    if (departure) patch(serverId, { departure: { ...departure, ...change } });
  }

  /** Сервер загрузился заново. */
  function welcome(serverId: string): void {
    patch(serverId, { departure: null, power: null, error: null });
    say(serverId, [i18n.global.t("maintenance.power.outcome.returned")], false);
    void read(serverId, true);
  }

  /** Спрашивает у сервера признак загрузки отдельным подключением. */
  function probe(serverId: string, background: boolean): Promise<BootSign> {
    return runOperation<BootSign>("probe_boot", { serverId }, { slot: probeSlotOf(serverId), background });
  }

  /** Начинает ждать сервер. Повторный вызов начинает срок заново. */
  function waitForReturn(serverId: string): void {
    const current = sessionCheck(serverId);
    if (!current) return;
    const since = Date.now();
    patchDeparture(serverId, { phase: "waiting", since, silence: null, same: false });
    /** Нужен ли ещё ответ: то же ожидание того же сеанса. */
    const wanted = (): boolean => {
      const { departure } = viewOf(serverId);
      return current() && departure?.phase === "waiting" && departure.since === since;
    };
    void keepAsking(serverId, wanted, since);
  }

  /** Спрашивает сервер, пока он не вернётся, не выйдет срок или не откажут во входе. */
  async function keepAsking(serverId: string, wanted: () => boolean, since: number): Promise<void> {
    let rejected = 0;
    let wait = probePeriodMs;
    for (;;) {
      await pause(wait);
      if (!wanted()) return;
      wait = probePeriodMs;
      try {
        const boot = await probe(serverId, true);
        if (!wanted()) return;
        const { departure } = viewOf(serverId);
        if (departure && isNewBoot(departure.boot, boot)) {
          welcome(serverId);
          return;
        }
        rejected = 0;
      } catch (error) {
        if (!wanted()) return;
        if (isPenalized(error)) wait = rejectedPauseMs;
        else rejected = isRejected(error) ? rejected + 1 : 0;
        if (rejected) wait = rejectedPauseMs;
        // Вход отклонён снова и снова или отказались отвечать на вопрос: дальше решает пользователь.
        if (!isPenalized(error) && (!isRejected(error) || rejected > rejectedRetries) && endSessionAfter(serverId, error)) return;
        if (error instanceof OperationCancelledError) return;
      }
      if (Date.now() - since > waitLimitMs) {
        patchDeparture(serverId, { phase: "late" });
        return;
      }
    }
  }

  /** Пользователь больше не ждёт сервер. */
  function stopWaiting(serverId: string): void {
    cancelRead(probeSlotOf(serverId));
    patchDeparture(serverId, { phase: "stopped" });
  }

  /** Проверяет один раз, вернулся ли сервер. */
  async function check(serverId: string): Promise<void> {
    const current = sessionCheck(serverId);
    const { departure } = viewOf(serverId);
    if (!current || !departure || departure.checking || departure.phase === "waiting") return;
    patchDeparture(serverId, { checking: true, silence: null, same: false });
    try {
      const boot = await probe(serverId, false);
      if (!current()) return;
      if (isNewBoot(departure.boot, boot)) welcome(serverId);
      else {
        patchDeparture(serverId, { same: true });
        say(serverId, [i18n.global.t("maintenance.power.outcome.same")], false);
      }
    } catch (error) {
      if (!current() || (!isPenalized(error) && endSessionAfter(serverId, error)) || error instanceof OperationCancelledError) return;
      patchDeparture(serverId, { silence: error });
    } finally {
      if (current()) patchDeparture(serverId, { checking: false });
    }
  }

  /**
   * Возвращает экран к серверу, который не уходил: команда ничего не сделала или
   * назначенное сняли. Сам экран этого не решает: выключение могло только начаться.
   */
  function comeBack(serverId: string): void {
    if (!viewOf(serverId).departure?.same) return;
    patch(serverId, { departure: null, notice: null });
    void read(serverId, false);
  }

  /** Показывает сообщение на экране сервера; `null` убирает его. */
  function setNotice(serverId: string, notice: Notice | null): void {
    patch(serverId, { notice });
  }

  /** Экран сервера ушёл со страницы: чтение бросается, а ожидание продолжается. */
  function leave(serverId: string): void {
    cancelRead(slotOf(serverId));
  }

  // Сеанс закрыт: всё о сервере стирается, следующий сеанс начинает с пустого места.
  watch(
    () => [...views.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const next = new Map(views.value);
      for (const serverId of closed) next.delete(serverId);
      views.value = next;
    },
    { flush: "sync" },
  );

  return { viewOf, read, readForecast, change, cancelPlan, waitForReturn, stopWaiting, check, comeBack, setNotice, leave };
});
