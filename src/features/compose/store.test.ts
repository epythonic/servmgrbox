/**
 * Проверки хранилища и действий экрана Compose: чьи это данные, что переживает
 * обновление, что стирает закрытый сеанс, вопросы с изменениями и итог.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ComposeChanges, ComposeFolder, ComposeProfile, ComposeProject, ComposeReason, Container } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: true, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };

/** Команда, дошедшая до бэкенда и ждущая ответа теста. */
interface Call {
  command: string;
  args: Record<string, unknown>;
  answer: (value: unknown) => void;
  fail: (error: unknown) => void;
}
let pending: Call[] = [];
/** Счётчик входов: у каждого сеанса своё время подключения. */
let logins = 0;

/** Контейнер службы, изменённый по `change`. */
function container(name: string, change: Partial<Container> = {}): Container {
  return { id: name, name, image: "nginx:1", state: "running", stateRaw: null, health: null, startedAt: null, finishedAt: null, runningSeconds: null, exitCode: null, outOfMemory: false, ports: [], restartPolicy: null, autoRemove: false, project: null, ...change };
}

/** Проект из `/srv/<имя>`; у каждой службы один контейнер. */
function project(name: string, services: Record<string, Partial<Container>> = { web: {}, db: {} }): ComposeProject {
  return { name, directory: `/srv/${name}`, files: [`/srv/${name}/compose.yml`], mixedFiles: false, services: Object.entries(services).map(([service, change]) => ({ name: service, containers: [container(`${name}-${service}-1`, change)] })) };
}

const listing = (...projects: ComposeProject[]) => ({ program: "docker compose", byName: true, projects, truncated: false });
const found = (...folders: ComposeFolder[]) => ({ folders, roots: ["/srv"], truncated: false });
const shopFolder: ComposeFolder = { directory: "/srv/shop", path: "/srv/shop/compose.yml", others: [] };

/** Изменения, о которых сказали файлы. */
const changes = (change: Partial<ComposeChanges> = {}): ComposeChanges => ({ predictable: true, created: [], recreated: [], reduced: [], unlisted: [], ...change });
/** Сведения из файлов с этими изменениями. */
const profile = (change: Partial<ComposeChanges> = {}): ComposeProfile => ({ name: "shop", services: [], changes: changes(change) });

/** Отказ бэкенда. */
function failure(reason: ComposeReason, change: { detail?: string; changes?: ComposeChanges; project?: ComposeProject } = {}) {
  return { kind: "composeFailed", reason, target: "shop", detail: "", changes: null, project: null, ...change };
}

/** Даёт очереди и хранилищу обработать ответы. */
async function settle(): Promise<void> {
  for (let step = 0; step < 5; step += 1) await new Promise((resolve) => setTimeout(resolve, 0));
}

/** Ждущая ответа команда этого сервера. */
function waiting(command: string, serverId = "a"): Call {
  const index = pending.findIndex((call) => call.command === command && call.args.serverId === serverId);
  const [call] = index < 0 ? [] : pending.splice(index, 1);
  if (!call) throw new Error(`${command} of ${serverId} was not called`);
  return call;
}

/** Отвечает на команду и ждёт, пока ответ обработан. */
async function answer(command: string, value: unknown, serverId = "a"): Promise<Record<string, unknown>> {
  const call = waiting(command, serverId);
  call.answer(value);
  await settle();
  return call.args;
}

/** Отвечает на команду ошибкой. */
async function refuse(command: string, error: unknown): Promise<void> {
  waiting(command).fail(error);
  await settle();
}

/** Сколько раз команда ушла на сервер. */
const sent = (command: string): number => tauri.invoke.mock.calls.filter(([name]) => name === command).length;

/** Чистые модули и подключённые серверы `a` и `b`; на экране проекты сервера `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { setLanguage } = await import("@/shared/i18n");
  const { useCompose } = await import("./store");
  const actions = await import("./actions");
  const confirm = await import("@/shared/ui/confirm");
  setLanguage("ru");
  await sessions.openSession("a");
  await sessions.openSession("b");
  const store = useCompose();
  store.enter("a");
  return { store, ...sessions, ...actions, ...confirm, state: () => store.stateOf("a") };
}

/** То же с прочитанными проектами, открытой страницей первого и сведениями о нём. */
async function withOpen(first: ComposeProject, change: Partial<ComposeChanges> = {}) {
  const all = await setup();
  await answer("find_compose_files", found());
  void all.store.read("a", true);
  await answer("list_compose_projects", listing(first));
  const [row] = all.store.rowsOf("a");
  if (!row) throw new Error("no row");
  all.store.show("a", row);
  await answer("read_compose_project", profile(change));
  return { ...all, row };
}

beforeEach(() => {
  pending = [];
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command, args = {}) => {
    if (command === "connect_server") return Promise.resolve({ serverId: args.serverId, connectedAt: `${++logins}`, capabilities });
    if (command === "cancel_operation" || command === "disconnect_server") return Promise.resolve(null);
    return new Promise((resolve, reject) => { pending.push({ command, args, answer: resolve, fail: reject }); });
  });
});

describe("compose store", () => {
  it("keeps every server apart and does not wait for the search of files", async () => {
    const { store, state } = await setup();
    void store.read("a", true);
    void store.read("b", true);
    await answer("list_compose_projects", listing(project("theirs")), "b");
    await answer("list_compose_projects", listing(project("ours")));
    expect(state()).toMatchObject({ list: { projects: [{ name: "ours" }] }, search: null, searching: 1 });
    expect(store.rowsOf("b").map((row) => row.name)).toEqual(["theirs"]);
    await answer("find_compose_files", found(shopFolder));
    expect(store.rowsOf("a").map((row) => row.name)).toEqual(["ours", "shop"]);
  });

  it("keeps what is shown when a read fails, and does not repeat the search by itself", async () => {
    const { store, state } = await setup();
    await answer("find_compose_files", found());
    void store.read("a", true);
    await answer("list_compose_projects", listing(project("shop")));
    void store.read("a", true);
    await refuse("list_compose_projects", failure("unavailable"));
    expect(state()).toMatchObject({ list: { projects: [{ name: "shop" }] }, error: { reason: "unavailable" }, reading: 0 });
    void store.read("a", true);
    await answer("list_compose_projects", listing());
    expect(state().error).toBeNull();
    expect(sent("find_compose_files")).toBe(1);
  });

  it("forgets a closed session and drops its late answers", async () => {
    const { store, state, closeSession, openSession } = await setup();
    void store.read("a", true);
    const late = waiting("list_compose_projects");
    closeSession("a");
    await openSession("a");
    late.answer(listing(project("old")));
    await settle();
    expect(state()).toMatchObject({ list: null, search: null, open: null });
  });

  it("looks for files again when the screen is opened again before the search was over", async () => {
    const { store, state } = await setup();
    store.leave("a");
    store.enter("a");
    await settle();
    const last = pending.filter((call) => call.command === "find_compose_files").at(-1);
    last?.answer(found(shopFolder));
    await settle();
    expect(state()).toMatchObject({ search: { folders: [{ path: shopFolder.path }] }, searching: 0 });
  });

  it("drops the files of a project that is no longer open", async () => {
    const { store, state } = await setup();
    void store.read("a", true);
    await answer("list_compose_projects", listing(project("shop"), project("blog")));
    const [blog, shop] = [...store.rowsOf("a")].reverse();
    if (!blog || !shop) throw new Error("no rows");
    store.show("a", shop);
    const late = waiting("read_compose_project");
    store.show("a", blog);
    late.answer(profile({ recreated: ["web"] }));
    await settle();
    expect(state()).toMatchObject({ open: { name: "blog" }, profile: null });
  });

  it("stays with a project that vanished only while its folder is there", async () => {
    const { store, state } = await withOpen(project("shop"));
    void store.find("a");
    await answer("find_compose_files", found(shopFolder));
    void store.read("a", true);
    await answer("list_compose_projects", listing());
    expect(state()).toMatchObject({ open: { key: "file:/srv/shop/compose.yml" }, notice: null });
    void store.find("a");
    await answer("find_compose_files", found());
    expect(state().open).toBeNull();
    expect(state().notice?.text).toEqual(["Проекта shop на сервере больше нет."]);
  });

  it("does not pass from a project to another one of the same folder", async () => {
    const { store, state } = await withOpen(project("shop"));
    const other = { ...project("shop"), name: "shop-test" };
    void store.read("a", true);
    await answer("list_compose_projects", listing(project("shop"), other));
    void store.read("a", true);
    await answer("list_compose_projects", listing(other));
    expect(state().open).toBeNull();
    expect(state().notice?.text).toEqual(["Проекта shop на сервере больше нет."]);
  });
});

describe("compose actions", () => {
  it("ask about the services that change, name only them, and send nothing when refused", async () => {
    const { row, runProjectAction, openConfirm } = await withOpen(project("shop"));
    const work = runProjectAction("a", row, "up");
    await answer("read_compose_project", profile({ recreated: ["web"] }));
    const text = openConfirm.value?.text.join(" ") ?? "";
    expect(text).toContain("web");
    expect(text).not.toContain("db");
    openConfirm.value?.answer(false);
    await settle();
    await answer("list_compose_projects", listing(project("shop")));
    await answer("read_compose_project", profile());
    await work;
    expect(sent("run_compose_action")).toBe(0);
  });

  it("ask again when the files changed after the question", async () => {
    const { row, runProjectAction, openConfirm, state } = await withOpen(project("shop"));
    void runProjectAction("a", row, "up");
    await answer("read_compose_project", profile({ recreated: ["web"], reduced: ["db"] }));
    openConfirm.value?.answer(true);
    await settle();
    const first = waiting("run_compose_action");
    expect(first.args.request).toEqual({ target: { kind: "known", name: "shop" }, action: "up", agreed: ["web", "db"], foretold: true });
    first.fail(failure("changed", { changes: changes({ recreated: ["db", "web"] }) }));
    await settle();
    expect(openConfirm.value?.text.join(" ")).toContain("db, web");
    expect(state().notice).toBeNull();
    openConfirm.value?.answer(true);
    await settle();
    const args = await answer("run_compose_action", { kind: "present", project: project("shop") });
    expect(args.request).toMatchObject({ agreed: ["db", "web"] });
    expect(state().notice).toEqual({ text: ["shop: файлы применены."], failed: false });
  });

  it("ask even when no service changes: networks are not compared", async () => {
    const { row, runProjectAction, openConfirm } = await withOpen(project("shop"));
    void runProjectAction("a", row, "up");
    await answer("read_compose_project", profile());
    expect(openConfirm.value?.text).toEqual([expect.stringContaining("Сети и тома заранее не сравниваются")]);
    openConfirm.value?.answer(true);
    await settle();
    const args = await answer("run_compose_action", { kind: "present", project: project("shop") });
    expect(args.request).toMatchObject({ action: "up", agreed: [], foretold: true });
  });

  it("rebuild only after naming what else is recreated", async () => {
    const { row, runProjectAction, openConfirm } = await withOpen(project("shop"));
    void runProjectAction("a", row, "rebuild");
    const built = { ...profile({ recreated: ["db"] }), services: [{ name: "web", image: null, built: true, dependsOn: [], environment: [], replicas: null }] };
    await answer("read_compose_project", built);
    expect(openConfirm.value?.text).toEqual([expect.stringContaining("собраны заново: web."), expect.stringContaining("пересозданы: db.")]);
    openConfirm.value?.answer(true);
    await settle();
    const args = await answer("run_compose_action", { kind: "present", project: project("shop") });
    expect(args.request).toMatchObject({ action: "rebuild", agreed: ["db"], foretold: true });
  });

  it("say so when the program cannot tell what will change", async () => {
    const { row, runProjectAction, openConfirm } = await withOpen(project("shop"), { predictable: false });
    void runProjectAction("a", row, "up");
    await answer("read_compose_project", profile({ predictable: false }));
    expect(openConfirm.value?.text.join(" ")).toContain("не показывает заранее");
  });

  it("name a service that ended at once, with its code", async () => {
    const { row, runProjectAction, openConfirm, state } = await withOpen(project("shop"));
    void runProjectAction("a", row, "restart");
    await settle();
    openConfirm.value?.answer(true);
    await settle();
    await answer("run_compose_action", { kind: "present", project: project("shop", { web: {}, db: { state: "exited", exitCode: 3 } }) });
    expect(state().notice).toEqual({ text: ["db запустилась и сразу завершилась, код 3. Причину ищите в её журнале."], failed: true });
    expect(state().list?.projects[0]?.services[1]?.containers[0]?.exitCode).toBe(3);
  });

  it("do not call an action failed when only the state could not be read, nor run it twice", async () => {
    const { row, runServiceAction, state } = await withOpen(project("shop", { web: { state: "exited", exitCode: 0 } }));
    void runServiceAction("a", row, "web", "start");
    void runServiceAction("a", row, "web", "start");
    await settle();
    await answer("run_compose_action", { kind: "unknown", detail: "timed out" });
    expect(state().notice?.failed).toBe(false);
    expect(state().notice?.text[0]).toContain("действие выполнено");
    expect(sent("run_compose_action")).toBe(1);
  });

  it("free the connection for long work from the search before they start, and go on searching after", async () => {
    const { store, state } = await setup();
    const { runProjectAction } = await import("./actions");
    void store.read("a", true);
    await answer("list_compose_projects", listing(project("shop")));
    const [row] = store.rowsOf("a");
    if (!row) throw new Error("no row");
    void runProjectAction("a", row, "pull");
    await settle();
    expect(state().searching).toBe(0);
    await answer("run_compose_action", { kind: "present", project: project("shop") });
    expect(state().notice?.text[0]).toContain("образы скачаны");
    await answer("list_compose_projects", listing(project("shop")));
    expect(sent("find_compose_files")).toBe(2);
  });

  it("follow a folder that became a running project, and back", async () => {
    const { store, state, runProjectAction, openConfirm } = await setup();
    await answer("find_compose_files", found(shopFolder));
    void store.read("a", true);
    await answer("list_compose_projects", listing());
    const [row] = store.rowsOf("a");
    if (!row) throw new Error("no row");
    store.show("a", row);
    await answer("read_compose_project", profile({ created: ["web", "db"] }));
    void runProjectAction("a", row, "up");
    await answer("read_compose_project", profile({ created: ["web", "db"] }));
    expect(openConfirm.value?.title).toBe("Запустить проект shop?");
    openConfirm.value?.answer(true);
    await settle();
    // Экран перечитал список раньше, чем действие кончилось: проект уже под своим именем, но ещё занят.
    void store.read("a", true);
    await answer("list_compose_projects", listing(project("shop")));
    const running = store.openRow("a");
    expect(running?.key).toBe("known:shop");
    expect(running && store.isActing("a", running)).toBe(true);
    await answer("run_compose_action", { kind: "present", project: project("shop") });
    if (!running) throw new Error("no row");
    expect(store.isActing("a", running)).toBe(false);
    await answer("list_compose_projects", listing(project("shop")));

    void runProjectAction("a", running, "down");
    await settle();
    expect(openConfirm.value?.text.join(" ")).toContain("Тома, образы и файлы проекта останутся");
    openConfirm.value?.answer(true);
    await settle();
    await answer("run_compose_action", { kind: "gone" });
    expect(state()).toMatchObject({ open: { key: "file:/srv/shop/compose.yml" }, notice: { failed: false } });
  });

  it("name the containers that the program did not stop or remove", async () => {
    const { row, runProjectAction, openConfirm, state } = await withOpen(project("shop"));
    for (const [action, left, words] of [["stop", { web: {}, db: { state: "exited", exitCode: 0 } }, "Ещё работают: shop-web-1."], ["down", { db: { state: "exited", exitCode: 0 } }, "Остались контейнеры: shop-db-1."]] as const) {
      const work = runProjectAction("a", row, action);
      await settle();
      openConfirm.value?.answer(true);
      await settle();
      await answer("run_compose_action", { kind: "present", project: project("shop", left) });
      expect(state().notice, action).toMatchObject({ failed: true, text: [expect.stringContaining(words)] });
      await answer("list_compose_projects", listing(project("shop")));
      await answer("read_compose_project", profile());
      await work;
    }
  });

  it("show the reason, the message of the program and the state that is left", async () => {
    const { row, runProjectAction, openConfirm, state } = await withOpen(project("shop"));
    void runProjectAction("a", row, "rebuild");
    await answer("read_compose_project", profile());
    openConfirm.value?.answer(true);
    await settle();
    await refuse("run_compose_action", failure("failed", { detail: "failed to solve", project: project("shop", { web: {} }) }));
    expect(state().notice).toMatchObject({ failed: true, text: ["Действие не удалось: shop", expect.stringContaining("failed to solve")] });
    expect(state().list?.projects[0]?.services).toHaveLength(1);
  });

  it("ask about more copies only when the service itself is recreated", async () => {
    const { row, scaleService, openConfirm } = await withOpen(project("shop"));
    void scaleService("a", row, "web", 2);
    await answer("read_compose_project", profile({ recreated: ["db"], created: ["new"] }));
    expect(openConfirm.value).toBeNull();
    const args = await answer("run_compose_action", { kind: "present", project: project("shop") });
    expect(args.request).toEqual({ target: { kind: "known", name: "shop" }, action: "scale", service: "web", replicas: 2, agreed: [], foretold: true });
  });

  it("ask nothing on another screen", async () => {
    const { store, row, runProjectAction, openConfirm } = await withOpen(project("shop"));
    void runProjectAction("a", row, "up");
    await settle();
    store.leave("a");
    await answer("read_compose_project", profile({ recreated: ["web"] }));
    expect(openConfirm.value).toBeNull();
    expect(sent("run_compose_action")).toBe(0);
  });
});
