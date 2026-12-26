/** Проверки чистых правил экрана Compose: слияние, порядок, поиск, состояния и применимые действия. */
import { describe, expect, it } from "vitest";
import type { ComposeChanges, ComposeDefinition, ComposeFolder, ComposeList, ComposeProfile, ComposeProject, ComposeSearch, Container } from "@/shared/api/models";
import { countServices, mergeProjects, parentOf, projectActions, projectState, serviceActions, serviceRows, visibleProjects, type ProjectMeans, type ProjectRow } from "./projects";

/** Контейнер, изменённый по `change`. */
function container(change: Partial<Container> = {}): Container {
  return { id: "1", name: "c", image: "nginx:1", state: "running", stateRaw: null, health: null, startedAt: null, finishedAt: null, runningSeconds: null, exitCode: null, outOfMemory: false, ports: [], restartPolicy: null, autoRemove: false, project: null, ...change };
}
const stopped = container({ state: "exited", exitCode: 143 });
const finished = container({ state: "exited", exitCode: 0 });
const failed = container({ state: "exited", exitCode: 3 });

/** Запущенный проект из `/srv/<имя>` с этими службами. */
function project(name: string, services: Record<string, Container[]>, change: Partial<ComposeProject> = {}): ComposeProject {
  return { name, directory: `/srv/${name}`, files: [`/srv/${name}/compose.yml`], mixedFiles: false, services: Object.entries(services).map(([service, containers]) => ({ name: service, containers })), ...change };
}

/** Запущенные проекты в ответе бэкенда. */
const listing = (...projects: ComposeProject[]): ComposeList => ({ program: "docker compose", byName: true, projects, truncated: false });
/** Найденные папки в ответе бэкенда. */
const searching = (...folders: ComposeFolder[]): ComposeSearch => ({ folders, roots: ["/srv"], truncated: false });
/** Папка с основным файлом и другими рядом. */
const folder = (directory: string, ...others: string[]): ComposeFolder => ({ directory, path: `${directory}/compose.yml`, others: others.map((name) => `${directory}/${name}`) });

/** Единственная строка такого проекта. */
function rowOf(of: ComposeProject): ProjectRow {
  const [row] = mergeProjects(listing(of), null);
  if (!row) throw new Error("no row");
  return row;
}

/** Имена по порядку показа. */
const names = (rows: readonly { name: string }[]): string => rows.map((row) => row.name).join(" ");

describe("compose projects", () => {
  it("join the running ones with the files found, and a folder in use is not repeated", () => {
    const rows = mergeProjects(
      listing(project("shop", { web: [container()] }), project("staging", { web: [container()] }, { directory: "/data/app", files: ["/srv/far/compose.yml"] })),
      searching(folder("/srv/shop", "docker-compose.prod.yml"), folder("/srv/far"), folder("/opt/blog", "extra.compose.yml")),
    );
    expect(rows.map((row) => row.key)).toEqual(["known:shop", "known:staging", "file:/opt/blog/compose.yml"]);
    expect(rows[0]?.others).toEqual(["/srv/shop/docker-compose.prod.yml"]);
    expect(rows[2]).toMatchObject({ name: "blog", target: { kind: "file", path: "/opt/blog/compose.yml" }, running: null, others: ["/opt/blog/extra.compose.yml"] });
  });

  it("show the running ones before the search is over", () => {
    expect(names(mergeProjects(listing(project("shop", {})), null))).toBe("shop");
    expect(mergeProjects(null, null)).toEqual([]);
  });

  it("have one word for their state", () => {
    const state = (...containers: Container[]): string => projectState(rowOf(project("a", { web: containers })));
    expect(state(container())).toBe("running");
    expect(state(container(), failed)).toBe("trouble");
    expect(state(container({ health: "unhealthy" }))).toBe("trouble");
    expect(state(container(), stopped)).toBe("partial");
    // Разовая служба сделала своё дело: проект работает целиком.
    expect(state(container(), finished)).toBe("running");
    expect(state(container(), container({ ...finished, restartPolicy: "always" }))).toBe("partial");
    expect(state(stopped)).toBe("stopped");
    expect(projectState({ ...rowOf(project("a", {})), running: null })).toBe("absent");
    expect(countServices(rowOf(project("a", { web: [container(), stopped], db: [stopped] })))).toEqual({ alive: 1, total: 2 });
  });

  it("put the ones in trouble first and the ones not started last", () => {
    const rows = mergeProjects(
      listing(project("zoo", { web: [failed] }), project("off", { web: [stopped] }), project("bee", { web: [container()] }), project("ant", { web: [container()], db: [stopped] })),
      searching(folder("/srv/new")),
    );
    expect(names(visibleProjects(rows, ""))).toBe("zoo ant bee off new");
    expect(names(visibleProjects(rows, " DB "))).toBe("ant");
    expect(names(visibleProjects(rows, "/srv/n"))).toBe("new");
  });

  it("offer only what may work", () => {
    const means: ProjectMeans = { program: "docker compose", byName: true, broken: false, built: false };
    const running = rowOf(project("a", { web: [container()] }));
    const off = rowOf(project("a", { web: [stopped] }));
    const mixed = rowOf(project("a", { web: [container()], db: [stopped] }));
    const fresh = { ...running, running: null };
    expect(projectActions(running, means)).toEqual(["up", "stop", "restart", "pull", "down"]);
    expect(projectActions(off, means)).toEqual(["up", "start", "pull", "down"]);
    expect(projectActions(mixed, { ...means, built: true })).toEqual(["up", "start", "stop", "restart", "pull", "rebuild", "down"]);
    expect(projectActions(fresh, means)).toEqual(["up", "pull"]);
    // Файлов нет или в них ошибка: остаётся то, что программа умеет по имени.
    expect(projectActions(running, { ...means, broken: true })).toEqual(["stop", "restart", "down"]);
    expect(projectActions(running, { ...means, broken: true, byName: false })).toEqual([]);
    expect(projectActions(fresh, { ...means, broken: true })).toEqual([]);
    expect(projectActions(running, { ...means, program: null })).toEqual([]);
  });

  it("know the folder of a file", () => {
    expect(parentOf("/srv/a b/compose.yml")).toBe("/srv/a b");
    expect(parentOf("/compose.yml")).toBe("/");
  });
});

describe("compose services", () => {
  /** Служба из файла. */
  const defined = (name: string): ComposeDefinition => ({ name, image: `${name}:1`, built: false, dependsOn: [], environment: [], replicas: null });
  /** Сведения из файлов с такими изменениями. */
  const profile = (services: string[], changes: Partial<ComposeChanges>): ComposeProfile => ({
    name: "shop", services: services.map(defined), changes: { predictable: true, created: [], recreated: [], reduced: [], unlisted: [], ...changes },
  });

  it("come from the containers and from the files, with what will happen to them", () => {
    const running = project("shop", { db: [failed], gone: [stopped], web: [container()] });
    const rows = serviceRows(running, profile(["web", "db", "new"], { created: ["new"], recreated: ["web"], unlisted: ["gone"] }));
    expect(rows.map((row) => [row.name, row.change])).toEqual([["db", "none"], ["web", "recreated"], ["gone", "unlisted"], ["new", "created"]]);
    expect(rows.map((row) => row.definition?.image ?? null)).toEqual(["db:1", "web:1", null, "new:1"]);
    expect(rows[3]?.containers).toEqual([]);
  });

  it("promise nothing when the program cannot tell or the files were not read", () => {
    const running = project("shop", { web: [container()] });
    expect(serviceRows(running, profile(["web"], { predictable: false }))[0]?.change).toBe("unknown");
    expect(serviceRows(running, null)[0]?.change).toBeNull();
    // Копий не хватает, и вдобавок настройки другие: важнее, что работающая служба остановится.
    expect(serviceRows(running, profile(["web"], { created: ["web"], recreated: ["web"] }))[0]?.change).toBe("recreated");
  });

  it("offer only what may work", () => {
    const actions = (...containers: Container[]) => serviceActions({ name: "web", containers, definition: null, change: null });
    expect(actions(container())).toEqual(["stop", "restart"]);
    expect(actions(container(), stopped)).toEqual(["start", "stop", "restart"]);
    expect(actions(stopped)).toEqual(["start"]);
    expect(actions()).toEqual([]);
  });
});
