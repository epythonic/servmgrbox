/**
 * Проверки хранилища и действий экранов контейнеров: чьи это данные, что
 * переживает обновление, что стирает закрытый сеанс, вопросы и итог действия.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Container, ContainerOutcome, ContainerProfile, ContainerReason } from "@/shared/api/models";
import { emptyForm } from "./creation";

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

/** Контейнер, изменённый по `change`; идентификатор — его имя. */
function container(name: string, change: Partial<Container> = {}): Container {
  return { id: name, name, image: "nginx:1", state: "running", stateRaw: null, health: null, startedAt: null, finishedAt: null, runningSeconds: null, exitCode: null, outOfMemory: false, ports: [], restartPolicy: null, autoRemove: false, project: null, ...change };
}

/** Сведения о контейнере. */
function profile(of: Container): ContainerProfile {
  return { container: of, command: null, mounts: [], networks: [], environment: [], memoryLimitBytes: null, cpuLimit: null, journal: [], journalError: null };
}

/** Итог удавшегося действия: контейнер на месте или его больше нет. */
function outcome(after: Container | null): ContainerOutcome {
  return after ? { kind: "present", container: after } : { kind: "gone" };
}

/** Отказ бэкенда. */
function failure(reason: ContainerReason, target: string, change: { detail?: string; container?: Container } = {}) {
  return { kind: "containerFailed", reason, target, detail: "", container: null, ...change };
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

/** Список в ответе бэкенда. */
const listing = (...items: unknown[]) => ({ runtime: "docker", items, truncated: false });

/** Чистые модули и подключённые серверы `a` и `b`; на экране контейнеры сервера `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { setLanguage } = await import("@/shared/i18n");
  const { useContainers } = await import("./store");
  const actions = await import("./actions");
  const confirm = await import("@/shared/ui/confirm");
  setLanguage("ru");
  await sessions.openSession("a");
  await sessions.openSession("b");
  const store = useContainers();
  store.enter("a", "containers");
  return { store, ...sessions, ...actions, ...confirm, list: () => store.stateOf("a").lists.containers };
}

/** То же с прочитанным списком контейнеров сервера `a`. */
async function withList(...items: Container[]) {
  const all = await setup();
  void all.store.read("a", "containers", true);
  await answer("list_containers", listing(...items));
  return all;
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

describe("containers store", () => {
  it("keeps every server and every section apart", async () => {
    const { store } = await setup();
    void store.read("a", "containers", true);
    void store.read("b", "containers", true);
    void store.read("a", "volumes", true);
    await answer("list_containers", listing(container("theirs")), "b");
    await answer("list_volumes", listing({ name: "data", driver: "local", mountpoint: null, inUse: true }));
    await answer("list_containers", listing(container("ours")));
    store.search("a", "volumes", "x");
    expect(store.stateOf("a").lists).toMatchObject({ containers: { items: [{ name: "ours" }], query: "" }, volumes: { items: [{ name: "data" }], query: "x" }, images: { items: null } });
    expect(store.stateOf("b").lists).toMatchObject({ containers: { items: [{ name: "theirs" }] }, volumes: { items: null, query: "" } });
  });

  it("keeps the list, the search and the choice when a read fails", async () => {
    const { store, list } = await withList(container("web"));
    store.search("a", "containers", "w");
    store.select("a", "containers", "web");
    void store.read("a", "containers", true);
    await refuse("list_containers", { kind: "message", message: "timed out" });
    expect(list()).toMatchObject({ items: [{ name: "web" }], query: "w", selected: "web", error: { message: "timed out" }, reading: 0 });
    void store.read("a", "containers", true);
    await answer("list_containers", listing(container("web", { state: "exited", exitCode: 1 })));
    expect(list()).toMatchObject({ items: [{ state: "exited" }], selected: "web", error: null });
  });

  it("forgets everything when the session closes and drops a late answer", async () => {
    const { store, closeSession, openSession, list } = await withList(container("web"));
    void store.read("a", "containers", true);
    const late = waiting("list_containers");
    closeSession("a");
    expect(list().items).toBeNull();
    await openSession("a");
    late.answer(listing(container("ghost")));
    await settle();
    expect(list().items).toBeNull();
  });

  it("reads the load apart from the list, and gives way to the user", async () => {
    const { store } = await withList(container("web"));
    void store.poll("a", "containers", true);
    await answer("list_containers", listing(container("web")));
    expect(sent("read_container_load")).toBe(1);
    void store.poll("a", "containers", false);
    await settle();
    expect(sent("cancel_operation")).toBe(1);
    await answer("list_containers", listing(container("web")));
    // Прерванное чтение нагрузки повторяется, а удачное ждёт своего срока.
    expect(sent("read_container_load")).toBe(2);
    // Первое ждёт ответа, который уже никому не нужен.
    waiting("read_container_load");
    await answer("read_container_load", [{ id: "web", cpuPercent: 1, memoryPercent: 2, memoryUsageBytes: 3, memoryLimitBytes: 4 }]);
    expect(store.stateOf("a").load).toHaveLength(1);
    void store.poll("a", "containers", true);
    await answer("list_containers", listing(container("web")));
    expect(sent("read_container_load")).toBe(2);
  });

  it("reads the details only while their panel is open", async () => {
    const { store } = await withList(container("web"), container("db"));
    store.select("a", "containers", "web");
    expect(sent("read_container")).toBe(0);
    store.showDetails("a", true);
    await answer("read_container", profile(container("web", { health: "healthy" })));
    expect(store.stateOf("a")).toMatchObject({ detailsOpen: true, profile: { container: { name: "web" } }, lists: { containers: { items: [{ health: "healthy" }, { name: "db" }] } } });
    store.select("a", "containers", "db");
    expect(store.stateOf("a").profile).toBeNull();
    expect(sent("read_container")).toBe(2);
  });

  it("says so when the chosen container is gone", async () => {
    const { store, list } = await withList(container("web"));
    store.select("a", "containers", "web");
    void store.read("a", "containers", true);
    await answer("list_containers", listing());
    expect(list()).toMatchObject({ selected: null, notice: { failed: false } });
    expect(list().notice?.text[0]).toContain("web");
  });

  it("calls a vanished container by its name even when its details were not open", async () => {
    const { store, list } = await withList(container("web", { id: "3f2a9c1b7d4e5566" }));
    store.select("a", "containers", "3f2a9c1b7d4e5566");
    void store.read("a", "containers", true);
    await answer("list_containers", listing());
    expect(list().notice?.text[0]).toContain("web");
  });
});

describe("container actions", () => {
  it("send nothing after a refusal and name the container in the question", async () => {
    const { runAction, openConfirm } = await withList(container("web"));
    const done = runAction("a", container("web"), "stop");
    expect(openConfirm.value?.text.join()).toContain("web");
    openConfirm.value?.answer(false);
    await done;
    expect(sent("run_container_action")).toBe(0);
  });

  it("call the stopping of one that removes itself a removal and tell that it is gone", async () => {
    const brief = container("brief", { autoRemove: true });
    const { runAction, openConfirm, list } = await withList(brief, container("web"));
    void runAction("a", container("web"), "stop");
    const ordinary = openConfirm.value;
    expect([ordinary?.confirmLabel, ordinary?.text.join(" ")]).toEqual(["Остановить", expect.stringContaining("пока его не запустят снова")]);
    ordinary?.answer(false);
    void runAction("a", brief, "restart");
    expect(openConfirm.value?.confirmLabel).toBe("Перезапустить");
    openConfirm.value?.answer(false);
    void runAction("a", brief, "stop");
    expect(openConfirm.value?.confirmLabel).toBe("Остановить и удалить");
    expect(openConfirm.value?.text.join(" ")).toMatch(/brief.*Остановка удалит его.*Запустить его снова не получится.*Именованные тома/u);
    openConfirm.value?.answer(true);
    await settle();
    await answer("run_container_action", outcome(null));
    await answer("list_containers", listing(container("web")));
    expect(list()).toMatchObject({ items: [{ name: "web" }], notice: { failed: false, text: ["brief завершился и удалил себя."] } });
  });

  it("show the state the server reported and read the list again", async () => {
    const { store, runAction, openConfirm, list } = await withList(container("web"));
    void runAction("a", container("web"), "stop");
    openConfirm.value?.answer(true);
    await settle();
    expect(store.stateOf("a").acting.has("web")).toBe(true);
    void runAction("a", container("web"), "stop");
    const args = await answer("run_container_action", outcome(container("web", { state: "exited", exitCode: 143 })));
    expect(args).toMatchObject({ container: "web", action: "stop" });
    expect(list()).toMatchObject({ items: [{ state: "exited" }], notice: null });
    expect(store.stateOf("a").acting.size).toBe(0);
    expect([sent("run_container_action"), sent("list_containers")]).toEqual([1, 2]);
  });

  it("do not call a container that ended at once started", async () => {
    const { runAction, list } = await withList(container("job", { state: "exited", exitCode: 0 }));
    const outcomes: [Container | null, boolean, string][] = [
      [container("job", { state: "exited", exitCode: 7 }), true, "код 7"],
      [container("job", { state: "restarting", exitCode: 3 }), true, "снова и снова"],
      [container("job", { state: "exited", exitCode: 0 }), false, "без ошибки"],
      [null, false, "удалил себя"],
    ];
    for (const [after, failed, words] of outcomes) {
      void runAction("a", container("job", { state: "exited" }), "start");
      await settle();
      await answer("run_container_action", outcome(after));
      expect(list().notice, words).toMatchObject({ failed });
      expect(list().notice?.text.join(" ")).toContain(words);
      await answer("list_containers", listing(container("job", { state: "exited" })));
    }
  });

  it("remove the row of a removed container without calling it vanished", async () => {
    const { store, runAction, openConfirm, list } = await withList(container("old", { state: "exited" }), container("web"));
    store.select("a", "containers", "old");
    void runAction("a", container("old", { state: "exited" }), "remove");
    openConfirm.value?.answer(true);
    await settle();
    await answer("run_container_action", outcome(null));
    await answer("list_containers", listing(container("web")));
    expect(list()).toMatchObject({ items: [{ name: "web" }], selected: null, notice: null });
  });

  it("explain a refusal by its reason, with the state and the words of the program", async () => {
    const { runAction, list } = await withList(container("web", { state: "exited" }));
    void runAction("a", container("web", { state: "exited" }), "start");
    await settle();
    await refuse("run_container_action", failure("failed", "web", { detail: "port is already allocated", container: container("web", { state: "created" }) }));
    expect(list().notice).toMatchObject({ failed: true });
    expect(list().notice?.text.join(" ")).toMatch(/web.*создан.*port is already allocated/);
    expect(list().items).toMatchObject([{ state: "created" }]);
  });

  it("say that an interrupted action may have run", async () => {
    const { runAction, list } = await withList(container("web", { state: "exited" }));
    void runAction("a", container("web", { state: "exited" }), "start");
    await settle();
    await refuse("run_container_action", { kind: "cancelled", message: "Operation cancelled" });
    expect(list().notice?.text[0]).toContain("могло выполниться");
    expect(sent("list_containers")).toBe(2);
  });
});

describe("creating a container", () => {
  const form = { ...emptyForm(), image: "nginx:1", name: "web" };

  it("keeps the form until it succeeds", async () => {
    const { store, createContainer } = await withList();
    void createContainer("a", form);
    await settle();
    await refuse("create_container", failure("nameTaken", "web"));
    await answer("list_containers", listing());
    expect(store.stateOf("a").creation).toMatchObject({ form: { image: "nginx:1" }, running: false });
    expect(store.stateOf("a").creation?.problem.join(" ")).toContain("Имя уже занято: web");
    void createContainer("a", form);
    await settle();
    expect(store.stateOf("a").creation).toMatchObject({ running: true, problem: [] });
    await answer("create_container", outcome(container("web")));
    expect(store.stateOf("a").creation).toBeNull();
  });

  it("is sent once, however often it is asked for", async () => {
    const { createContainer } = await withList();
    void createContainer("a", form);
    void createContainer("a", form);
    await settle();
    expect(sent("create_container")).toBe(1);
  });

  it("is not called a failure when only the state could not be read", async () => {
    const { store, createContainer, list } = await withList();
    void createContainer("a", form);
    await settle();
    await answer("create_container", { kind: "unknown", detail: "daemon is busy" });
    expect(store.stateOf("a").creation).toBeNull();
    expect(list().notice).toMatchObject({ failed: false });
    expect(list().notice?.text.join(" ")).toMatch(/web.*выполнено.*daemon is busy/);
  });

  it("tells about a container that was created but not started", async () => {
    const { store, createContainer, list } = await withList();
    void createContainer("a", form);
    await settle();
    await refuse("create_container", failure("failed", "nginx:1", { detail: "port is already allocated", container: container("web", { state: "created" }) }));
    expect(list().items).toMatchObject([{ name: "web", state: "created" }]);
    expect(store.stateOf("a").creation?.problem.join(" ")).toContain("web создан, но не запущен");
  });
});

describe("images, volumes and networks", () => {
  it("are removed by name after a question that tells about the data", async () => {
    const { store, removeResource, openConfirm } = await setup();
    store.enter("a", "volumes");
    void store.read("a", "volumes", true);
    await answer("list_volumes", listing({ name: "data", driver: "local", mountpoint: null, inUse: false }));
    void removeResource("a", "volumes", "data");
    expect(openConfirm.value?.text.join()).toMatch(/data.*Восстановить их нельзя/);
    openConfirm.value?.answer(true);
    await settle();
    expect(await answer("remove_container_resource", null)).toMatchObject({ kind: "volume", name: "data" });
    expect(store.stateOf("a").lists.volumes.items).toEqual([]);
  });

  it("stay on the screen when they are in use", async () => {
    const { store, removeResource, openConfirm } = await setup();
    store.enter("a", "networks");
    void store.read("a", "networks", true);
    await answer("list_networks", listing({ id: "1", name: "shop", driver: "bridge", scope: "local", builtin: false }));
    void removeResource("a", "networks", "shop");
    openConfirm.value?.answer(true);
    await settle();
    await refuse("remove_container_resource", failure("inUse", "shop", { detail: "has active endpoints" }));
    expect(store.stateOf("a").lists.networks).toMatchObject({ items: [{ name: "shop" }], notice: { failed: true } });
  });

  it("tell on the screen why one was not created", async () => {
    const { store, createResource } = await setup();
    const refused = createResource("a", "volumes", "data");
    await settle();
    await refuse("create_container_resource", failure("nameTaken", "data"));
    expect((await refused)?.join(" ")).toContain("Имя уже занято: data");
    expect(store.stateOf("a").lists.volumes.notice).toMatchObject({ failed: true });
  });

  it("pull an image and tell about it on their own screen", async () => {
    const { store, pullImage } = await setup();
    void pullImage("a", "nginx:1");
    await settle();
    await answer("pull_image", null);
    expect(store.stateOf("a").lists.images.notice?.text[0]).toContain("nginx:1");
    expect(store.stateOf("a").lists.containers.notice).toBeNull();
  });
});
