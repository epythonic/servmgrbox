/**
 * Проверки хранилища и действий экрана «Службы»: чьи это данные, что переживает
 * обновление, что стирает закрытый сеанс, вопросы и итог действия.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ServiceProfile, ServiceUnit } from "@/shared/api/models";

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

/** Служба, изменённая по `change`. */
function unit(name: string, change: Partial<ServiceUnit> = {}): ServiceUnit {
  return { name, description: null, load: "loaded", active: "active", sub: "running", autostart: "enabled", autostartRaw: null, guardsAccess: false, ...change };
}

/** Сведения о службе. */
function profile(of: ServiceUnit): ServiceProfile {
  return { unit: of, since: null, mainPid: null, memoryBytes: null, tasks: null, command: null, unitFile: null, result: null, exitStatus: null, canReload: true, journal: [], journalPartial: false };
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

/** Команды, которые ушли на сервер, кроме отмены и подключения. */
function sent(command: string): Record<string, unknown>[] {
  return tauri.invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args ?? {});
}

/** Чистые модули и подключённые серверы `a` и `b`; на экране сервер `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { setLanguage } = await import("@/shared/i18n");
  const { useServices } = await import("./store");
  const actions = await import("./actions");
  const confirm = await import("@/shared/ui/confirm");
  const { operations } = await import("@/shared/api/operations");
  setLanguage("ru");
  await sessions.openSession("a");
  await sessions.openSession("b");
  const store = useServices();
  store.enter("a");
  return { store, ...sessions, ...actions, ...confirm, operations };
}

/** То же с прочитанным списком служб сервера `a`. */
async function withList(...units: ServiceUnit[]) {
  const all = await setup();
  void all.store.read("a", true);
  await answer("list_services", { units, truncated: false });
  return all;
}

describe("services store", () => {
  beforeEach(() => {
    pending = [];
    tauri.invoke.mockReset();
    tauri.invoke.mockImplementation((command, args = {}) => {
      if (command === "connect_server") return Promise.resolve({ serverId: args.serverId, connectedAt: "now", capabilities });
      if (command === "cancel_operation" || command === "disconnect_server") return Promise.resolve(null);
      return new Promise((resolve, reject) => { pending.push({ command, args, answer: resolve, fail: reject }); });
    });
  });

  it("keeps the services, the search and the choice of every server apart", async () => {
    const { store } = await setup();
    void store.read("a", true);
    void store.read("b", true);
    await answer("list_services", { units: [unit("b.service")], truncated: false }, "b");
    await answer("list_services", { units: [unit("a.service")], truncated: true });
    store.search("a", "web");
    store.setFilter("a", "failed");
    expect(store.stateOf("a")).toMatchObject({ units: [{ name: "a.service" }], truncated: true, query: "web", filter: "failed" });
    expect(store.stateOf("b")).toMatchObject({ units: [{ name: "b.service" }], truncated: false, query: "", filter: "all", selected: null });
  });

  it("keeps the search, the choice and the details when the list is read again", async () => {
    const { store } = await withList(unit("a.service"), unit("b.service"));
    store.search("a", "service");
    store.select("a", "a.service");
    await answer("read_service", profile(unit("a.service")));
    store.showDetails("a", true);
    void store.read("a", true);
    await answer("list_services", { units: [unit("b.service"), unit("a.service", { active: "failed" })], truncated: false });
    expect(store.stateOf("a")).toMatchObject({ query: "service", selected: "a.service", detailsOpen: true, profile: { unit: { name: "a.service" } } });
  });

  it("does not wipe what is shown when a read fails", async () => {
    const { store } = await withList(unit("a.service"));
    const { readAt } = store.stateOf("a");
    void store.read("a", true);
    waiting("list_services").fail({ kind: "message", message: "timed out" });
    await settle();
    expect(store.stateOf("a")).toMatchObject({ units: [{ name: "a.service" }], readAt, error: { message: "timed out" }, reading: false });
    void store.read("a", true);
    await answer("list_services", { units: [], truncated: false });
    expect(store.stateOf("a").error).toBeNull();
  });

  it("says that the chosen service is gone and closes its details", async () => {
    const { store } = await withList(unit("a.service"), unit("b.service"));
    store.select("a", "a.service");
    store.showDetails("a", true);
    await answer("read_service", profile(unit("a.service")));
    void store.read("a", true);
    await answer("list_services", { units: [unit("b.service")], truncated: false });
    expect(store.stateOf("a")).toMatchObject({ selected: null, detailsOpen: false, profile: null, notice: { text: ["Службы a.service на сервере больше нет."] } });
  });

  it("drops the details of a service that is no longer chosen", async () => {
    const { store } = await withList(unit("a.service"), unit("b.service"));
    store.select("a", "a.service");
    const late = waiting("read_service");
    store.select("a", "b.service");
    late.answer(profile(unit("a.service")));
    await settle();
    expect(store.stateOf("a").profile).toBeNull();
    expect((await answer("read_service", profile(unit("b.service")))).service).toBe("b.service");
    expect(store.stateOf("a").profile?.unit.name).toBe("b.service");
  });

  it("forgets a server when its session closes and drops a late answer", async () => {
    const { store, closeSession } = await withList(unit("a.service"));
    void store.read("a", true);
    const late = waiting("list_services");
    closeSession("a");
    late.answer({ units: [unit("late.service")], truncated: false });
    await settle();
    expect(store.stateOf("a")).toMatchObject({ units: null, readAt: null });
  });

  it("reads the details again when the panel is opened", async () => {
    const { store } = await withList(unit("a.service"));
    store.select("a", "a.service");
    await answer("read_service", profile(unit("a.service")));
    store.showDetails("a", true);
    await answer("read_service", profile(unit("a.service", { active: "failed" })));
    expect(store.stateOf("a").profile?.unit.active).toBe("failed");
    store.showDetails("a", true);
    expect(pending).toEqual([]);
  });

  it("keeps the journal read as root when a scheduled reading brings only a part", async () => {
    const { store } = await withList(unit("a.service"));
    store.enter("a");
    store.select("a", "a.service");
    expect((await answer("read_service", { ...profile(unit("a.service")), journal: ["whole"] })).wholeJournal).toBe(true);
    store.showDetails("a", true);
    await answer("read_service", { ...profile(unit("a.service")), journal: ["whole"] });
    void store.poll("a", true);
    await answer("list_services", { units: [unit("a.service")], truncated: false });
    const part = { ...profile(unit("a.service", { sub: "exited" })), journal: [], journalPartial: true };
    expect((await answer("read_service", part)).wholeJournal).toBe(false);
    expect(store.stateOf("a").profile).toMatchObject({ unit: { sub: "exited" }, journal: ["whole"], journalPartial: false });
  });

  it("closes the session after a rejected login instead of trying again every period", async () => {
    const { store, isConnected } = await withList(unit("a.service"));
    void store.read("a", true);
    waiting("list_services").fail({ kind: "connectionFailed", step: "authentication", server: "a", host: "h", port: 22, detail: "", target: null, message: "" });
    await settle();
    expect(isConnected("a")).toBe(false);
  });
});

describe("service actions", () => {
  beforeEach(() => { pending = []; });

  it("starts without a question and shows the new state at once", async () => {
    const stopped = unit("web.service", { active: "inactive", sub: "dead" });
    const { store, runAction, openConfirm } = await withList(stopped);
    const done = runAction("a", stopped, "start");
    expect(openConfirm.value).toBeNull();
    await settle();
    expect(store.stateOf("a").acting.has("web.service")).toBe(true);
    expect(await answer("run_service_action", profile(unit("web.service")))).toMatchObject({ serverId: "a", service: "web.service", action: "start", accessLossAccepted: false });
    expect(store.stateOf("a").units?.[0]?.active).toBe("active");
    expect(store.stateOf("a").acting.size).toBe(0);
    await answer("list_services", { units: [unit("web.service")], truncated: false });
    await done;
    expect(store.stateOf("a").notice).toBeNull();
  });

  it("sends nothing when the user refuses", async () => {
    const web = unit("web.service");
    const { runAction, openConfirm } = await withList(web);
    for (const action of ["stop", "disable"] as const) {
      const done = runAction("a", web, action);
      expect(openConfirm.value?.text.join(" "), action).toContain("web.service");
      expect(openConfirm.value?.danger, action).toBeUndefined();
      openConfirm.value?.answer(false);
      await done;
    }
    expect(sent("run_service_action")).toEqual([]);
  });

  it("asks about the loss of access and only then sends the consent", async () => {
    const ssh = unit("ssh.service", { guardsAccess: true });
    const { runAction, openConfirm } = await withList(ssh);
    const refused = runAction("a", ssh, "stop");
    expect(openConfirm.value).toMatchObject({ danger: true, title: "Потерять доступ к серверу?" });
    openConfirm.value?.answer(false);
    await refused;
    expect(sent("run_service_action")).toEqual([]);
    void runAction("a", ssh, "disable");
    expect(openConfirm.value?.danger).toBe(true);
    openConfirm.value?.answer(true);
    await settle();
    expect(waiting("run_service_action").args).toMatchObject({ action: "disable", accessLossAccepted: true });
  });

  it("asks before restarting the access service but claims no consent", async () => {
    const ssh = unit("ssh.service", { guardsAccess: true });
    const { runAction, openConfirm } = await withList(ssh);
    void runAction("a", ssh, "restart");
    expect(openConfirm.value?.danger).toBeUndefined();
    openConfirm.value?.answer(true);
    await settle();
    expect(waiting("run_service_action").args).toMatchObject({ action: "restart", accessLossAccepted: false });
  });

  it("names the reason, the state it left and the message of systemd", async () => {
    const stopped = unit("web.service", { active: "inactive" });
    const { store, runAction, operations } = await withList(stopped);
    void runAction("a", stopped, "start");
    await settle();
    waiting("run_service_action").fail({ kind: "serviceFailed", reason: "failed", unit: "web.service", detail: "Job failed.", profile: profile(unit("web.service", { active: "failed" })) });
    await settle();
    expect(store.stateOf("a").units?.[0]?.active).toBe("failed");
    expect(store.stateOf("a").notice).toEqual({ failed: true, text: ["Действие со службой не удалось: web.service", "Сейчас служба: упала.", "Сообщение сервера: Job failed."] });
    const result = operations.value.results.find((item) => item.outcome === "failed");
    expect(result?.message).toBe("Действие со службой не удалось: web.service Сообщение сервера: Job failed.");
  });

  it("says that an interrupted action may have run and reads the list again", async () => {
    const stopped = unit("web.service", { active: "inactive" });
    const { store, runAction } = await withList(stopped);
    const before = sent("list_services").length;
    void runAction("a", stopped, "start");
    await settle();
    waiting("run_service_action").fail({ kind: "cancelled", message: "Operation cancelled" });
    await settle();
    expect(store.stateOf("a").notice?.text[0]).toContain("могло выполниться");
    expect(sent("list_services").length).toBe(before + 1);
  });

  it("does not let an answer read before the action bring the old state back", async () => {
    const web = unit("web.service");
    const { store, runAction, openConfirm } = await withList(web);
    store.select("a", "web.service");
    const staleProfile = waiting("read_service");
    void store.read("a", true);
    const staleList = waiting("list_services");
    void runAction("a", web, "stop");
    openConfirm.value?.answer(true);
    await settle();
    await answer("run_service_action", profile(unit("web.service", { active: "inactive" })));
    staleProfile.answer(profile(web));
    staleList.answer({ units: [web], truncated: false });
    await settle();
    expect(store.stateOf("a").units?.[0]?.active).toBe("inactive");
    expect(store.stateOf("a").profile?.unit.active).toBe("inactive");
  });

  it("keeps asking about an instance of a template it stopped, which systemd forgets", async () => {
    const instance = unit("vpn@office.service", { autostart: "disabled" });
    const plain = unit("web.service", { active: "inactive" });
    const { runAction, openConfirm } = await withList(instance, plain);
    void runAction("a", instance, "stop");
    openConfirm.value?.answer(true);
    await settle();
    await answer("run_service_action", profile({ ...instance, active: "inactive" }));
    expect((await answer("list_services", { units: [plain], truncated: false })).keep).toEqual(["vpn@office.service"]);
    void runAction("a", plain, "start");
    await settle();
    await answer("run_service_action", profile(unit("web.service")));
    expect(waiting("list_services").args.keep).toEqual(["vpn@office.service"]);
  });

  it("does not run the same service twice at once and does not read for a screen nobody watches", async () => {
    const stopped = unit("web.service", { active: "inactive" });
    const { store, runAction } = await withList(stopped);
    const before = sent("list_services").length;
    const first = runAction("a", stopped, "start");
    await runAction("a", stopped, "start");
    await settle();
    expect(sent("run_service_action")).toHaveLength(1);
    store.leave("a");
    await answer("run_service_action", profile(unit("web.service")));
    await first;
    expect(sent("list_services").length).toBe(before);
  });
});
