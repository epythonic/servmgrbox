/**
 * Проверки хранилища и действий экрана «Пакеты»: чьи это данные, согласие с
 * планом, исход после потерянного ответа и куда он попадает.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Package, PackagePlan, PackageState } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };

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

/** Состояние с этими пакетами версии 1.0. */
function packages(names: string[], change: Partial<PackageState> = {}): PackageState {
  const items = names.map((name): Package => ({ name, version: "1.0", architecture: "all", description: "", held: false, upgrade: null }));
  return { manager: "apt", packages: items, upgradesKnown: true, detail: "", listsUpdatedAt: 1, work: { status: "idle" }, unfinished: [], interrupted: false, reboot: { state: "unknown", running: "" }, ...change };
}

/** План установки этого пакета. */
function plan(name: string, line = `Inst ${name}`): PackagePlan {
  return { installs: [{ name, from: null, to: "1.0", security: null }], upgrades: [], removals: [], staying: [], approximate: false, accessUnknown: false, downloadBytes: null, lines: [line] };
}
const jq = { kind: "install", name: "jq" } as const;
const busy = { work: { status: "busy", program: "apt-get" } } as const;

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

/** Чистые модули и подключённые серверы `a` и `b`; на экране пакеты сервера `a`. */
async function setup(first: PackageState = packages(["bash"])) {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { operations } = await import("@/shared/api/operations");
  const { setLanguage } = await import("@/shared/i18n");
  const { usePackages } = await import("./store");
  const actions = await import("./actions");
  setLanguage("ru");
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  const store = usePackages();
  store.enter("a");
  const reading = store.read("a", false);
  await settle();
  await answer("read_packages", first);
  await reading;
  const state = () => store.stateOf("a");
  return { store, operations, ...sessions, ...actions, state, notice: () => state().notice?.text.join(" ") ?? "" };
}

beforeEach(() => {
  pending = [];
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command, args = {}) => {
    if (command === "connect_server") {
      logins += 1;
      return Promise.resolve({ serverId: args.serverId, connectedAt: `login ${String(logins)}`, capabilities });
    }
    if (["disconnect_server", "cancel_operation"].includes(command)) return Promise.resolve(undefined);
    return new Promise((resolve, reject) => { pending.push({ command, args, answer: resolve, fail: reject }); });
  });
});

describe("packages store", () => {
  it("keeps the packages, the search and the choice of every server apart", async () => {
    const { store, state } = await setup();
    store.search("a", "ba");
    store.select("a", "bash");
    await answer("read_package", { version: "1.0", description: "", homepage: null, installedBytes: null, depends: [] });
    const reading = store.read("b", false);
    await settle();
    await answer("read_packages", packages(["musl"]), "b");
    await reading;
    expect(state()).toMatchObject({ selected: "bash", queries: { upgrades: "ba" } });
    expect(store.stateOf("b")).toMatchObject({ selected: null, queries: { upgrades: "" } });
    expect(store.stateOf("b").packages?.packages[0]?.name).toBe("musl");
  });

  it("drops the answer of a closed session and forgets the server", async () => {
    const { store, state, closeSession } = await setup();
    void store.read("a", true);
    await settle();
    closeSession("a");
    await answer("read_packages", packages(["curl"]));
    expect(state().packages).toBeNull();
  });

  it("keeps what is shown when a later read fails", async () => {
    const { store, state } = await setup();
    void store.read("a", true);
    await settle();
    await refuse("read_packages", { kind: "message", message: "timed out" });
    expect(state().packages?.packages).toHaveLength(1);
    expect(state().error).not.toBeNull();
  });

  it("shows the answer to the last search only", async () => {
    const { store, state } = await setup();
    store.setTab("a", "repositories");
    store.search("a", "ngi");
    void store.findInRepositories("a");
    await settle();
    const late = waiting("search_packages");
    store.search("a", "jq");
    void store.findInRepositories("a");
    await settle();
    late.answer({ packages: [{ name: "nginx", description: "" }], more: false });
    await settle();
    expect(state()).toMatchObject({ found: null, searching: true });
    await answer("search_packages", { packages: [{ name: "jq", description: "" }], more: false });
    expect(state().found?.packages[0]?.name).toBe("jq");
    store.search("a", "j");
    await store.findInRepositories("a");
    expect(state()).toMatchObject({ found: null, searching: false });
    expect(sent("search_packages")).toBe(2);
  });

  it("repeats the search and the details that were dropped with the screen", async () => {
    const { store, state } = await setup();
    store.setTab("a", "repositories");
    store.search("a", "apache");
    void store.findInRepositories("a");
    await settle();
    await answer("search_packages", { packages: [{ name: "apache2", description: "" }], more: false });
    store.search("a", "nginx");
    store.select("a", "bash");
    await settle();
    // Ушли в паузе после нажатия клавиши: искать ещё не начинали.
    store.leave("a");
    waiting("read_package").answer({ version: "late", description: "", homepage: null, installedBytes: null, depends: [] });
    await settle();
    expect(state().details).toBeNull();
    store.enter("a");
    await settle();
    // Найденное по прежнему запросу под новым не показывается.
    expect(state()).toMatchObject({ found: null, searching: true });
    expect((await answer("search_packages", { packages: [], more: false })).query).toBe("nginx");
    expect(state()).toMatchObject({ foundFor: "nginx", searching: false });
    await answer("read_package", { version: "1.0", description: "", homepage: null, installedBytes: null, depends: [] });
    expect(state().details?.version).toBe("1.0");
    // Всё прочитано: повторный показ сервер не спрашивает.
    store.leave("a");
    store.enter("a");
    await settle();
    expect([sent("search_packages"), sent("read_package")]).toEqual([2, 2]);
  });

  it("says that a cancelled search or reading did not succeed", async () => {
    const { store, state } = await setup();
    store.setTab("a", "repositories");
    store.search("a", "nginx");
    void store.findInRepositories("a");
    store.select("a", "bash");
    await settle();
    await refuse("search_packages", { kind: "cancelled", message: "cancelled" });
    await refuse("read_package", { kind: "cancelled", message: "cancelled" });
    expect(state()).toMatchObject({ found: null, foundFor: null, searching: false });
    expect(state().searchError).not.toBeNull();
    expect(state().detailsError).not.toBeNull();
    // Повторный выбор той же строки читает сведения снова.
    store.select("a", "bash");
    await settle();
    expect(state().detailsError).toBeNull();
    store.select("a", "bash");
    await settle();
    expect(sent("read_package")).toBe(2);
  });
});

describe("a package change", () => {
  it("is sent once, with the lines of the plan that was agreed to", async () => {
    const { state, askChange, acceptChange, notice } = await setup();
    void askChange("a", jq);
    await settle();
    await answer("plan_package_change", plan("jq"));
    expect(state().question).toMatchObject({ change: jq, changed: false });
    expect(sent("run_package_change")).toBe(0);
    void acceptChange("a");
    void acceptChange("a");
    await settle();
    expect(state()).toMatchObject({ question: null, acting: true });
    const args = await answer("run_package_change", { status: "done", newSettings: [] });
    expect(args).toMatchObject({ change: jq, lines: ["Inst jq"] });
    await answer("read_packages", packages(["bash", "jq"]));
    expect(sent("run_package_change")).toBe(1);
    expect(notice()).toBe("Пакет jq установлен.");
    expect(state().acting).toBe(false);
  });

  it("does nothing when the question is declined or the plan is refused", async () => {
    const { state, askChange, declineChange, notice } = await setup();
    void askChange("a", jq);
    await settle();
    await answer("plan_package_change", plan("jq"));
    declineChange("a");
    expect(state().question).toBeNull();
    void askChange("a", { kind: "remove", name: "openssh-server" });
    await settle();
    await refuse("plan_package_change", { kind: "packageFailed", reason: "protected", names: ["openssh-server"], detail: "" });
    expect(state()).toMatchObject({ question: null, planning: false });
    expect(notice()).toContain("openssh-server");
    expect(sent("run_package_change")).toBe(0);
  });

  it("asks again when the plan on the server is another one", async () => {
    const { state, askChange, acceptChange } = await setup();
    void askChange("a", jq);
    await settle();
    await answer("plan_package_change", plan("jq"));
    void acceptChange("a");
    await settle();
    await refuse("run_package_change", { kind: "packageFailed", reason: "changed", names: ["jq"], detail: "" });
    await answer("read_packages", packages(["bash"]));
    await answer("plan_package_change", plan("jq", "Inst jq (2.0)"));
    expect(state().question).toMatchObject({ changed: true, plan: { lines: ["Inst jq (2.0)"] } });
    expect(sent("run_package_change")).toBe(1);
  });

  it("does not open a question over another server", async () => {
    const { store, state, askChange } = await setup();
    void askChange("a", jq);
    await settle();
    store.leave("a");
    await answer("plan_package_change", plan("jq"));
    expect(state().question).toBeNull();
  });

  it("is followed to its outcome when the server works on without the app", async () => {
    const { store, state, askChange, acceptChange, followAwaited, isOccupied, notice } = await setup();
    void askChange("a", jq);
    await settle();
    await answer("plan_package_change", plan("jq"));
    void acceptChange("a");
    await settle();
    await answer("run_package_change", { status: "continues" });
    await answer("read_packages", packages(["bash"], busy));
    expect(state().awaited?.change).toEqual(jq);
    expect(isOccupied("a")).toBe(true);
    // Пока сервер занят, об исходе не спрашивают.
    await followAwaited("a");
    expect(sent("check_package_change")).toBe(0);
    void store.read("a", true);
    await settle();
    await answer("read_packages", packages(["bash", "jq"]));
    void followAwaited("a");
    await settle();
    const args = await answer("check_package_change", { status: "done", newSettings: null });
    expect(args).toMatchObject({ change: jq, plan: { lines: ["Inst jq"] } });
    await answer("read_packages", packages(["bash", "jq"]));
    expect(state().awaited).toBeNull();
    expect(notice()).toBe("Пакет jq установлен.");
    expect(sent("run_package_change")).toBe(1);
  });

  it("tells its outcome in the list of operations when nobody looks at the screen", async () => {
    const { store, operations, askChange, acceptChange, state } = await setup();
    void askChange("a", jq);
    await settle();
    await answer("plan_package_change", plan("jq"));
    void acceptChange("a");
    await settle();
    store.leave("a");
    await answer("run_package_change", { status: "partly", remaining: ["jq"], detail: "E: no", newSettings: [] });
    expect(state().notice).toBeNull();
    expect(operations.value.results.some(({ message }) => message?.includes("Осталось: jq"))).toBe(true);
  });

  it("is not awaited any more after the session is closed", async () => {
    const { state, askChange, acceptChange, closeSession } = await setup();
    void askChange("a", jq);
    await settle();
    await answer("plan_package_change", plan("jq"));
    void acceptChange("a");
    await settle();
    await answer("run_package_change", { status: "continues" });
    await answer("read_packages", packages(["bash"], busy));
    closeSession("a");
    expect(state()).toMatchObject({ awaited: null, packages: null });
  });
});

describe("repository lists", () => {
  it("are refreshed once and a partial refresh is not called a success", async () => {
    const { state, refreshLists, notice } = await setup();
    void refreshLists("a");
    void refreshLists("a");
    await settle();
    await answer("refresh_package_lists", { complete: false, detail: "E: unreachable" });
    await answer("read_packages", packages(["bash"]));
    expect(sent("refresh_package_lists")).toBe(1);
    expect(state().notice?.failed).toBe(true);
    expect(notice()).toContain("E: unreachable");
  });

  it("asks about a proposed change even if the server was busy the last time it was seen", async () => {
    const { store, state, askProposed, isOccupied } = await setup(packages(["bash"], busy));
    expect(isOccupied("a")).toBe(true);
    store.propose("a", { kind: "upgradeSecurity" });
    void askProposed("a");
    await settle();
    await answer("plan_package_change", plan("bash"));
    expect(state().question?.change).toEqual({ kind: "upgradeSecurity" });
  });

  it("tells that a proposed change has to wait for another one", async () => {
    const { store, state, askChange, acceptChange, askProposed, notice } = await setup();
    void askChange("a", jq);
    await settle();
    await answer("plan_package_change", plan("jq"));
    void acceptChange("a");
    await settle();
    store.propose("a", { kind: "upgradeSecurity" });
    void askProposed("a");
    await settle();
    expect(sent("plan_package_change")).toBe(1);
    expect(state()).toMatchObject({ proposed: null, question: null });
    expect(notice()).toContain("ещё не закончилось");
  });

  it("hands the change asked for by another section over once", async () => {
    const { store, state, closeSession } = await setup();
    store.propose("b", { kind: "upgradeSecurity" });
    expect(state().proposed).toBeNull();
    expect(store.takeProposed("b")).toEqual({ kind: "upgradeSecurity" });
    expect(store.takeProposed("b")).toBeNull();
    store.propose("a", { kind: "upgradeSecurity" });
    closeSession("a");
    expect(store.takeProposed("a")).toBeNull();
  });
});
