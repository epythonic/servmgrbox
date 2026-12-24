/**
 * Чистые правила экрана «Службы»: какие службы подходят под поиск и отбор,
 * сколько их каждого вида и какие действия к службе применимы.
 */
import type { ServiceAction, ServiceUnit } from "@/shared/api/models";

/** Период, через который экран перечитывает список сам. */
export const refreshPeriodMs = 10_000;

/** Сколько строк таблица показывает сразу и добавляет по «показать ещё». */
export const pageSize = 300;

/** Отбор служб по состоянию. */
export type UnitFilter = "all" | "failed" | "running" | "stopped";

/** Порядок кнопок отбора. */
export const unitFilters: readonly UnitFilter[] = ["all", "failed", "running", "stopped"];

/** Работает ли служба: у неё есть что остановить, даже если она ещё запускается. */
export function isRunning(unit: ServiceUnit): boolean {
  return unit.active === "active" || unit.active === "activating" || unit.active === "reloading" || unit.active === "deactivating";
}

/** Подходит ли служба под отбор. */
function fits(unit: ServiceUnit, filter: UnitFilter): boolean {
  if (filter === "failed") return unit.active === "failed";
  if (filter === "running") return isRunning(unit);
  if (filter === "stopped") return unit.active === "inactive";
  return true;
}

/** Сколько служб подходит под каждый отбор без учёта поиска. */
export function countUnits(units: readonly ServiceUnit[]): Record<UnitFilter, number> {
  const count = (filter: UnitFilter): number => units.filter((unit) => fits(unit, filter)).length;
  return { all: units.length, failed: count("failed"), running: count("running"), stopped: count("stopped") };
}

/**
 * Службы, подходящие под поиск и отбор: упавшие первыми, остальные в порядке
 * сервера. Порядок восстанавливается здесь, потому что состояние одной службы
 * меняется после действия раньше, чем перечитан весь список.
 */
export function visibleUnits(units: readonly ServiceUnit[], query: string, filter: UnitFilter): ServiceUnit[] {
  const needle = query.trim().toLowerCase();
  const found = units.filter((unit) => fits(unit, filter)
    && (needle === "" || unit.name.toLowerCase().includes(needle) || (unit.description ?? "").toLowerCase().includes(needle)));
  return [...found.filter((unit) => unit.active === "failed"), ...found.filter((unit) => unit.active !== "failed")];
}

/**
 * Действия, которые могут удаться и что-то изменят. `canReload` — умеет ли
 * служба перечитывать настройки; `null`, пока сведения о ней не прочитаны.
 */
export function actionsFor(unit: ServiceUnit, canReload: boolean | null): ServiceAction[] {
  const masked = unit.load === "masked" || unit.autostart === "masked";
  const usable = unit.load === "loaded" && !masked;
  const actions: ServiceAction[] = [];
  if (isRunning(unit)) {
    actions.push("stop");
    if (usable) actions.push("restart");
    if (usable && unit.active === "active" && canReload === true) actions.push("reload");
  } else if (usable) {
    actions.push("start");
  }
  if (usable && (unit.autostart === "disabled" || unit.autostart === "runtime")) actions.push("enable");
  if (usable && (unit.autostart === "enabled" || unit.autostart === "runtime")) actions.push("disable");
  return actions;
}
