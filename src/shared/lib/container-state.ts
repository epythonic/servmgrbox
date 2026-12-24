/**
 * Состояние контейнера: что считать неисправностью и как назвать его словами.
 * Этим пользуются «Контейнеры» и Compose.
 */
import type { Container } from "../api/models";
import { i18n } from "../i18n";

/**
 * Коды, которыми кончается контейнер, остановленный снаружи: Ctrl+C, SIGKILL
 * и SIGTERM. Ошибкой программы они не считаются.
 */
const stoppedFromOutside: ReadonlySet<number> = new Set([130, 137, 143]);

/** Завершился ли контейнер с ошибкой. При нехватке памяти система шлёт тот же SIGKILL, но это не остановка. */
export function endedBadly(container: Container): boolean {
  if (container.outOfMemory) return true;
  return container.state === "exited" && container.exitCode !== null && container.exitCode !== 0 && !stoppedFromOutside.has(container.exitCode);
}

/** Требует ли контейнер внимания. */
export function inTrouble(container: Container): boolean {
  return container.state === "restarting" || container.state === "dead" || container.health === "unhealthy" || endedBadly(container);
}

/** Есть ли у контейнера что остановить. */
export function isAlive(container: Container): boolean {
  return container.state === "running" || container.state === "restarting" || container.state === "paused";
}

/** Состояние контейнера словами вместе с кодом завершения и нехваткой памяти. */
export function stateText(container: Container): string {
  const { t } = i18n.global;
  const state = container.state === "other" ? container.stateRaw ?? t("containers.state.other") : t(`containers.state.${container.state}`);
  return [state, ...(container.exitCode === null ? [] : [t("containers.code", { code: container.exitCode })]), ...(container.outOfMemory ? [t("containers.outOfMemory")] : [])].join(", ");
}
