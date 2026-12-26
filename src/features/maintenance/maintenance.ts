/**
 * Правила «Обслуживания» без окна и сервера: сколько осталось до назначенного,
 * чем грозит перезагрузка, какой срок можно назначить и та ли это загрузка.
 */
import type { AccessForecast, BootSign, CleanupOutcome, CleanupSizes, PowerPlan, PowerState } from "@/shared/api/models";

/** Через сколько экран перечитывает состояние сервера. */
export const refreshPeriodMs = 10_000;
/** Пауза между проверками, вернулся ли сервер. */
export const probePeriodMs = 5_000;
/**
 * Пауза после отклонённого входа и сколько раз его повторить: в начале загрузки
 * systemd ещё не пускает обычных пользователей, а новый OpenSSH за частые
 * неудачные входы блокирует адрес.
 */
export const rejectedPauseMs = 20_000;
export const rejectedRetries = 2;
/** Сколько ждать сервер после перезагрузки. */
export const waitLimitMs = 600_000;

/** Готовые сроки в минутах и пределы своего. */
export const delays: readonly number[] = [10, 30, 60];
export const shortestDelay = 10;
export const longestDelay = 1440;

/** Сколько журнала можно оставить, мегабайт. */
export const keptSizes: readonly number[] = [100, 200, 500];

/** Годится ли срок. */
export function isDelay(minutes: number): boolean {
  return Number.isInteger(minutes) && minutes >= shortestDelay && minutes <= longestDelay;
}

/** Назначенное на сервере; `null`, если не назначено ничего или этого не узнать. */
export function planOf(state: PowerState): PowerPlan | null {
  return state.plan.state === "planned" ? state.plan.plan : null;
}

/**
 * Сколько секунд осталось до назначенного. Считается по часам сервера: часы
 * компьютера дают только время, прошедшее с чтения (`readAt`).
 */
export function secondsLeft(plan: PowerPlan, state: PowerState, readAt: number, now: number): number {
  return plan.atMicros / 1_000_000 - state.serverTime - (now - readAt) / 1000;
}

/** Другая ли это загрузка сервера. */
export function isNewBoot(before: BootSign, after: BootSign): boolean {
  return before.bootId !== after.bootId || before.initStarted !== after.initStarted;
}

/** Почему доступ после перезагрузки пропадёт. Пусто, если причин не видно. */
export function risksOf(forecast: AccessForecast): ("configInvalid" | "autostartOff")[] {
  return [
    ...(forecast.config.state === "invalid" ? ["configInvalid" as const] : []),
    ...(forecast.autostart === "no" ? ["autostartOff" as const] : []),
  ];
}

/** Чего о доступе узнать не удалось. */
export function unknownsOf(forecast: AccessForecast): ("configUnknown" | "autostartUnknown")[] {
  return [
    ...(forecast.config.state === "unknown" ? ["configUnknown" as const] : []),
    ...(forecast.autostart === "unknown" ? ["autostartUnknown" as const] : []),
  ];
}

/** Имена без повторов: один человек часто открывает несколько терминалов. */
export function uniqueNames(names: readonly string[]): string {
  return [...new Set(names.filter((name) => name !== ""))].join(", ");
}

/** Есть ли на сервере хоть одна готовая очистка. Непрочитанное из-за прав тоже считается. */
export function hasCleanups(sizes: CleanupSizes): boolean {
  return sizes.gap !== null || sizes.journalBytes !== null || sizes.manager !== "" || sizes.containers !== null || sizes.containersClosed || sizes.containersDetail !== "";
}

/** Освободила ли очистка место. `null` — программа этого не сказала. */
export function hasFreed(outcome: CleanupOutcome): boolean | null {
  if (outcome.outcome === "measured") return outcome.afterBytes < outcome.beforeBytes;
  return null;
}
