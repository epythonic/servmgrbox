/**
 * Чистые правила экранов контейнеров: порядок, поиск, отбор, ключ записи и
 * действия, применимые к контейнеру.
 */
import type { Container, ContainerAction, ContainerImage, ContainerLoad, ContainerNetwork, ContainerVolume } from "@/shared/api/models";

/** Период, через который экран перечитывает список сам. */
export const refreshPeriodMs = 10_000;

/** Как часто читается нагрузка: программа измеряет её около двух секунд. */
export const loadPeriodMs = 20_000;

/** Сколько строк таблица показывает сразу и добавляет по «показать ещё». */
export const pageSize = 300;

/** Список одного вида ресурсов. */
export type ResourceSection = "containers" | "images" | "volumes" | "networks";

/** Запись каждого списка. */
export interface ItemOf {
  containers: Container;
  images: ContainerImage;
  volumes: ContainerVolume;
  networks: ContainerNetwork;
}

/** Имя образа так, как его называют программе; безымянный называется идентификатором. */
export function imageName(image: ContainerImage): string {
  return image.repository && image.tag ? `${image.repository}:${image.tag}` : image.id;
}

/** Чем запись отличается от остальных в своём списке: по этому ключу её помнит выбор. */
export const keyOf: { [S in ResourceSection]: (item: ItemOf[S]) => string } = {
  containers: (item) => item.id,
  images: imageName,
  volumes: (item) => item.name,
  networks: (item) => item.name,
};

/** Отбор контейнеров по состоянию. */
export type ContainerFilter = "all" | "trouble" | "running" | "stopped";

/** Порядок кнопок отбора. */
export const containerFilters: readonly ContainerFilter[] = ["all", "trouble", "running", "stopped"];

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

/** Подходит ли контейнер под отбор. */
function fits(container: Container, filter: ContainerFilter): boolean {
  if (filter === "trouble") return inTrouble(container);
  if (filter === "running") return isAlive(container);
  if (filter === "stopped") return !isAlive(container);
  return true;
}

/** Сколько контейнеров подходит под каждый отбор без учёта поиска. */
export function countContainers(containers: readonly Container[]): Record<ContainerFilter, number> {
  const count = (filter: ContainerFilter): number => containers.filter((item) => fits(item, filter)).length;
  return { all: containers.length, trouble: count("trouble"), running: count("running"), stopped: count("stopped") };
}

/** Есть ли искомое в одном из текстов; регистр не важен, пустой поиск подходит всему. */
function mentions(query: string, texts: readonly (string | null)[]): boolean {
  const needle = query.trim().toLowerCase();
  return needle === "" || texts.some((text) => text?.toLowerCase().includes(needle));
}

/** Место контейнера в списке: сначала требующие внимания, потом работающие. */
function rank(container: Container): number {
  if (inTrouble(container)) return 0;
  return isAlive(container) ? 1 : 2;
}

/** Контейнеры, подходящие под поиск и отбор, по порядку показа. */
export function visibleContainers(containers: readonly Container[], query: string, filter: ContainerFilter): Container[] {
  return containers
    .filter((item) => fits(item, filter) && mentions(query, [item.name, item.image, item.project, item.id]))
    .sort((left, right) => rank(left) - rank(right) || left.name.localeCompare(right.name));
}

/** Образы, подходящие под поиск: безымянные последними. */
export function visibleImages(images: readonly ContainerImage[], query: string): ContainerImage[] {
  return images
    .filter((item) => mentions(query, [imageName(item), item.id]))
    .sort((left, right) => Number(left.repository === null) - Number(right.repository === null) || imageName(left).localeCompare(imageName(right)));
}

/** Тома или сети, подходящие под поиск, по имени. */
export function visibleNamed<T extends { name: string; driver: string | null }>(items: readonly T[], query: string): T[] {
  return items.filter((item) => mentions(query, [item.name, item.driver])).sort((left, right) => left.name.localeCompare(right.name));
}

/** Действия, которые могут удаться при этом состоянии. */
export function actionsFor(container: Container): ContainerAction[] {
  switch (container.state) {
    case "running": return ["stop", "restart", "pause"];
    case "restarting": return ["stop", "restart"];
    case "paused": return ["unpause"];
    case "exited":
    case "created": return ["start", "remove"];
    case "dead": return ["remove"];
    case "removing":
    case "other": return [];
  }
}

/** Нагрузка контейнера: программа называет его началом полного идентификатора. */
export function loadOf(container: Container, load: readonly ContainerLoad[]): ContainerLoad | null {
  return load.find((item) => item.id !== "" && container.id.startsWith(item.id)) ?? null;
}
