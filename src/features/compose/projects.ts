/**
 * Чистые правила экрана Compose: один список из запущенных проектов и файлов
 * на диске, состояние проекта и службы, порядок, поиск и применимые действия.
 */
import type { ComposeAction, ComposeChanges, ComposeDefinition, ComposeFolder, ComposeList, ComposeProfile, ComposeProject, ComposeSearch, ComposeTarget, Container } from "@/shared/api/models";
import { inTrouble, isAlive } from "@/shared/lib/container-state";

/** Период, через который экран перечитывает запущенные проекты сам. */
export const refreshPeriodMs = 10_000;

/** Больше копий одной службы бэкенд не запустит. */
export const maxReplicas = 100;

/** Строка списка: запущенный проект или папка с файлами, которые ещё не запускали. */
export interface ProjectRow {
  /** Отличает строку от остальных; по нему её помнит выбор. */
  key: string;
  /** Как проект назвать бэкенду. */
  target: ComposeTarget;
  name: string;
  /** Папка проекта; `null` — программа её не записала. */
  directory: string | null;
  /** Проект, каким его видно по контейнерам; `null` — он не запущен. */
  running: ComposeProject | null;
  /** Файлы проекта. */
  files: readonly string[];
  /** Другие файлы Compose той же папки: в проект они не входят. */
  others: readonly string[];
}

/** Состояние проекта одним словом. */
export type ProjectState = "trouble" | "running" | "partial" | "stopped" | "absent";

/** Папка, в которой лежит файл или папка. */
export function parentOf(path: string): string {
  return path.slice(0, path.lastIndexOf("/")) || "/";
}

/** Имя файла или папки без пути; у корня остаётся косая черта. */
function baseOf(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1) || path;
}

/** Ключ строки запущенного проекта. */
export function keyOfRunning(name: string): string {
  return `known:${name}`;
}

/**
 * Складывает запущенные проекты и найденные файлы. Папка, проект которой уже
 * запущен, второй строкой не становится: её остальные файлы названы у него.
 */
export function mergeProjects(list: ComposeList | null, search: ComposeSearch | null): ProjectRow[] {
  const folders = search?.folders ?? [];
  const running = (list?.projects ?? []).map((project): ProjectRow => {
    const around = folders.filter((folder) => folder.directory === project.directory).flatMap((folder) => [folder.path, ...folder.others]);
    return {
      key: keyOfRunning(project.name),
      target: { kind: "known", name: project.name },
      name: project.name,
      directory: project.directory,
      running: project,
      files: project.files,
      others: around.filter((path) => !project.files.includes(path)),
    };
  });
  /** Относится ли папка к запущенному проекту: он из неё или взял её основной файл. */
  const taken = (folder: ComposeFolder): boolean => running.some((row) => row.directory === folder.directory || row.files.includes(folder.path));
  const found = folders.filter((folder) => !taken(folder)).map((folder): ProjectRow => ({
    key: `file:${folder.path}`,
    target: { kind: "file", path: folder.path },
    name: baseOf(folder.directory),
    directory: folder.directory,
    running: null,
    files: [folder.path],
    others: folder.others,
  }));
  return [...running, ...found];
}

/** Все контейнеры проекта. */
export function containersOf(project: ComposeProject | null): Container[] {
  return project?.services.flatMap((service) => service.containers) ?? [];
}

/** Состояние проекта. Служба, которая закончила свою работу без ошибки, «частично» его не делает. */
export function projectState(row: ProjectRow): ProjectState {
  const containers = containersOf(row.running);
  if (!containers.length) return "absent";
  if (containers.some(inTrouble)) return "trouble";
  if (!containers.some(isAlive)) return "stopped";
  const finished = (item: Container): boolean => item.state === "exited" && item.exitCode === 0 && item.restartPolicy === null;
  return containers.every((item) => isAlive(item) || finished(item)) ? "running" : "partial";
}

/** Сколько служб проекта работает и сколько их всего запускали. */
export function countServices(row: ProjectRow): { alive: number; total: number } {
  const services = row.running?.services ?? [];
  return { alive: services.filter((service) => service.containers.some(isAlive)).length, total: services.length };
}

const ranks: Record<ProjectState, number> = { trouble: 0, partial: 1, running: 1, stopped: 2, absent: 3 };

/** Проекты, подходящие под поиск, по порядку показа: сначала требующие внимания. */
export function visibleProjects(rows: readonly ProjectRow[], query: string): ProjectRow[] {
  const needle = query.trim().toLowerCase();
  /** Есть ли искомое в имени, папке или имени службы. */
  const fits = (row: ProjectRow): boolean => [row.name, row.directory ?? "", ...(row.running?.services.map((service) => service.name) ?? [])]
    .some((text) => text.toLowerCase().includes(needle));
  return rows
    .filter((row) => needle === "" || fits(row))
    .sort((left, right) => ranks[projectState(left)] - ranks[projectState(right)] || left.name.localeCompare(right.name) || left.key.localeCompare(right.key));
}

/** Что известно о возможностях действовать с проектом. */
export interface ProjectMeans {
  /** Программа Compose; `null` — её на сервере нет. */
  program: string | null;
  /** Программа умеет останавливать, запускать и удалять проект без его файлов. */
  byName: boolean;
  /** Файлы проекта прочитать не удалось. */
  broken: boolean;
  /** В файлах есть служба, образ которой собирается; `null` — файлы ещё не прочитаны. */
  built: boolean | null;
}

/** Действия, которые могут удаться с проектом сейчас. */
export function projectActions(row: ProjectRow, means: ProjectMeans): ComposeAction[] {
  if (means.program === null) return [];
  const containers = containersOf(row.running);
  const withFiles: ComposeAction[] = means.broken ? [] : ["up"];
  const images: ComposeAction[] = means.broken ? [] : means.built ? ["pull", "rebuild"] : ["pull"];
  if (!containers.length) return [...withFiles, ...images];
  if (means.broken && !means.byName) return [];
  const state: ComposeAction[] = [
    ...(containers.some((item) => !isAlive(item)) ? ["start" as const] : []),
    ...(containers.some(isAlive) ? ["stop" as const, "restart" as const] : []),
  ];
  return [...withFiles, ...state, ...images, "down"];
}

/** Что сделает со службой применение файлов. */
export type ServiceChange = "created" | "recreated" | "reduced" | "unlisted" | "none" | "unknown";

/** Служба проекта: из файлов, из контейнеров или из тех и других. */
export interface ServiceRow {
  name: string;
  /** Копии службы; пусто, если она не создана. */
  containers: readonly Container[];
  /** Как она описана в файлах; `null` — там её нет или файлы не прочитаны. */
  definition: ComposeDefinition | null;
  /** `null` — файлы не прочитаны. */
  change: ServiceChange | null;
}

/** Что сделает со службой применение файлов. Пересоздание важнее нехватки копий. */
function changeOf(name: string, changes: ComposeChanges): ServiceChange {
  if (changes.recreated.includes(name)) return "recreated";
  if (changes.created.includes(name)) return "created";
  if (changes.reduced.includes(name)) return "reduced";
  if (changes.unlisted.includes(name)) return "unlisted";
  return changes.predictable ? "none" : "unknown";
}

/** Службы проекта по порядку показа: сначала требующие внимания, несозданные последними. */
export function serviceRows(project: ComposeProject | null, profile: ComposeProfile | null): ServiceRow[] {
  const running = new Map(project?.services.map((service) => [service.name, service.containers]) ?? []);
  const defined = new Map(profile?.services.map((service) => [service.name, service]) ?? []);
  /** Место службы в таблице. */
  const rank = (row: ServiceRow): number => {
    if (row.containers.some(inTrouble)) return 0;
    if (row.containers.some(isAlive)) return 1;
    return row.containers.length ? 2 : 3;
  };
  return [...new Set([...running.keys(), ...defined.keys()])]
    .map((name): ServiceRow => ({
      name,
      containers: running.get(name) ?? [],
      definition: defined.get(name) ?? null,
      change: profile && changeOf(name, profile.changes),
    }))
    .sort((left, right) => rank(left) - rank(right) || left.name.localeCompare(right.name));
}

/** Действие, которое можно выполнить с одной службой. */
export type ServiceAction = "start" | "stop" | "restart";

/** Действия, которые могут удаться со службой сейчас. Они идут по её контейнерам, и Compose им не нужен. */
export function serviceActions(service: ServiceRow): ServiceAction[] {
  return [
    ...(service.containers.some((item) => !isAlive(item)) ? ["start" as const] : []),
    ...(service.containers.some(isAlive) ? ["stop" as const, "restart" as const] : []),
  ];
}
