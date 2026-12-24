/**
 * Проверки хранилища и действий экрана «Cron»: чьи это данные, что переживает
 * обновление, вопрос об удалении, чем кончается запись и куда попадает итог.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { CronJob, CronList } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, networkTool: "ss", journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };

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

/** Задача пользователя; идентификатор меняется вместе с содержимым, как у бэкенда. */
function job(command: string, schedule = "0 2 * * *", change: Partial<CronJob> = {}): CronJob {
  return { id: `user:${schedule}${command}${String(change.enabled ?? true)}:0`, origin: { kind: "user" }, user: "root", schedule, summary: { kind: "custom" }, command, enabled: true, run: { kind: "unknown" }, ...change };
}

/** Список с этими задачами. */
function listing(...jobs: CronJob[]): CronList {
  return { clock: "2026-12-24T12:00:00+03:00", program: "debian", daemon: "running", jobs, userFailure: null, unread: [], cut: [] };
}

/** Даёт очереди и хранилищу обработать ответы. */
async function settle(): Promise<void> {
  for (let step = 0; step < 5; step += 1) await new Promise((resolve) => setTimeout(resolve, 0));
}

/** Ждущая ответа команда этого сервера. */
function waiting(command: string, serverId = "a"): Call {
  const index = pending.findIndex((call) => call.command === command && (call.args.serverId ?? serverId) === serverId);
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

/** Чистые модули и подключённые серверы `a` и `b`; на экране задачи сервера `a`. */
async function setup(...jobs: CronJob[]) {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { operations } = await import("@/shared/api/operations");
  const { setLanguage } = await import("@/shared/i18n");
  const { useCron } = await import("./store");
  const actions = await import("./actions");
  const confirm = await import("@/shared/ui/confirm");
  setLanguage("ru");
  await sessions.openSession("a");
  await sessions.openSession("b");
  const store = useCron();
  store.enter("a");
  void store.read("a", true);
  await answer("list_cron_jobs", listing(...jobs));
  return { store, operations, ...sessions, ...actions, ...confirm, state: () => store.stateOf("a") };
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

describe("cron store", () => {
  it("keeps every server apart", async () => {
    const { store, state } = await setup(job("/ours"));
    void store.read("b", true);
    await answer("list_cron_jobs", listing(job("/theirs")), "b");
    expect(state().list?.jobs[0]?.command).toBe("/ours");
    expect(store.stateOf("b").list?.jobs[0]?.command).toBe("/theirs");
  });

  it("keeps what is shown when a reading fails, and the choice while the job is there", async () => {
    const { store, state } = await setup(job("/a"), job("/b"));
    store.select("a", job("/b").id);
    void store.read("a", true);
    await refuse("list_cron_jobs", { kind: "message", message: "timed out" });
    expect(state()).toMatchObject({ error: { message: "timed out" }, selected: job("/b").id });
    expect(state().list?.jobs).toHaveLength(2);
    void store.read("a", true);
    await answer("list_cron_jobs", listing(job("/b")));
    expect(state()).toMatchObject({ error: null, selected: job("/b").id });
    void store.read("a", true);
    await answer("list_cron_jobs", listing(job("/a")));
    expect(state().selected).toBeNull();
  });

  it("forgets everything with the session and ignores its late answer", async () => {
    const { store, state, closeSession, openSession } = await setup(job("/a"));
    store.search("a", "x");
    void store.read("a", true);
    const late = waiting("list_cron_jobs");
    await closeSession("a");
    expect(state()).toMatchObject({ list: null, query: "" });
    await openSession("a");
    late.answer(listing(job("/old")));
    await settle();
    expect(state().list).toBeNull();
  });
});

describe("cron actions", () => {
  it("asks before deleting, naming the job, and sends nothing after a refusal", async () => {
    const target = job("/backup --all", "0 9 * * 1-5", { summary: { kind: "weekly", days: [1, 2, 3, 4, 5], times: [540] } });
    const { runAction, openConfirm } = await setup(target);
    void runAction("a", target, "delete");
    await settle();
    expect(openConfirm.value?.text.slice(0, 2)).toEqual(["по будням в 9:00 — 0 9 * * 1-5", "/backup --all"]);
    openConfirm.value?.answer(false);
    await settle();
    expect(sent("run_cron_action")).toBe(0);
    void runAction("a", target, "delete");
    await settle();
    openConfirm.value?.answer(true);
    await settle();
    expect(await answer("run_cron_action", { status: "done" })).toMatchObject({ id: target.id, action: "delete" });
  });

  it("follows the job after its line has changed", async () => {
    const same = [job("/same"), job("/same", "0 2 * * *", { id: "user:second" })];
    const { store, runAction, state } = await setup(...same);
    store.select("a", "user:second");
    void runAction("a", { ...job("/same"), id: "user:second" }, "disable");
    await settle();
    expect(state().acting.has("user:second")).toBe(true);
    await answer("run_cron_action", { status: "done" });
    await answer("list_cron_jobs", listing(job("/same"), job("/same", "0 2 * * *", { id: "user:new", enabled: false })));
    expect(state()).toMatchObject({ selected: "user:new", notice: null });
    expect(state().acting.size).toBe(0);
  });

  it("says on the screen that nothing was written, and rereads the list", async () => {
    const { runAction, state } = await setup(job("/a"));
    void runAction("a", job("/a"), "disable");
    await settle();
    await answer("run_cron_action", { status: "gone" });
    await answer("list_cron_jobs", listing(job("/b")));
    expect(state().notice).toMatchObject({ failed: true });
    expect(state().notice?.text[0]).toContain("больше нет");
    expect(state().list?.jobs[0]?.command).toBe("/b");
  });

  it("tells the outcome in the list of operations when the screen was left", async () => {
    const { store, operations, runAction, state } = await setup(job("/a"));
    void runAction("a", job("/a"), "disable");
    await settle();
    store.leave("a");
    await answer("run_cron_action", { status: "changed" });
    expect(sent("list_cron_jobs")).toBe(1);
    expect(state().notice).toBeNull();
    expect(operations.value.results.some((result) => result.serverId === "a" && JSON.stringify(result).includes("изменился"))).toBe(true);
  });

  it("explains a refusal by its code and shows the server's words beside it", async () => {
    const { runAction, state } = await setup(job("/a"));
    void runAction("a", job("/a"), "enable");
    await settle();
    await refuse("run_cron_action", { kind: "cronFailed", reason: "rejected", target: "", detail: "bad minute", field: null, hint: null });
    expect(state().notice?.text[0]).toContain("не принял новый crontab");
    expect(state().notice?.text[1]).toContain("bad minute");
  });
});

describe("cron form", () => {
  const draft = { id: job("/a").id, schedule: "0  3 * * *", command: " /a --new ", enabled: true };

  it("returns the outcome with the list already reread", async () => {
    const { saveJob, state } = await setup(job("/a"));
    for (const status of ["changed", "gone"] as const) {
      const outcome = saveJob("a", draft);
      await settle();
      expect(await answer("save_cron_job", { status })).toMatchObject({ input: draft });
      await answer("list_cron_jobs", listing(job("/other")));
      expect(await outcome).toEqual({ status });
      expect(state().list?.jobs[0]?.command).toBe("/other");
      expect(state().notice).toBeNull();
    }
  });

  it("chooses the job that was saved", async () => {
    const { saveJob, state } = await setup(job("/a"));
    const outcome = saveJob("a", draft);
    await settle();
    await answer("save_cron_job", { status: "done" });
    const saved = job("/a --new", "0 3 * * *");
    await answer("list_cron_jobs", listing(saved));
    expect(await outcome).toEqual({ status: "done" });
    expect(state().selected).toBe(saved.id);
  });

  it("hands a refusal and a cancellation to the form", async () => {
    const { saveJob } = await setup(job("/a"));
    const refused = saveJob("a", draft);
    await settle();
    const error = { kind: "cronFailed", reason: "field", target: "24", detail: "", field: "hour", hint: null };
    await refuse("save_cron_job", error);
    await answer("list_cron_jobs", listing(job("/a")));
    expect(await refused).toEqual({ status: "failed", error });
    const cancelled = saveJob("a", draft);
    await settle();
    await refuse("save_cron_job", { kind: "cancelled", message: "Operation cancelled" });
    await answer("list_cron_jobs", listing(job("/a")));
    expect(await cancelled).toEqual({ status: "cancelled" });
  });

  it("finds out whether a write cut off by the connection went through", async () => {
    const { saveJob, landedJob } = await setup(job("/a"), job("/a --new", "0 3 * * *", { id: "user:twin" }));
    const cut = saveJob("a", draft);
    await settle();
    const error = { kind: "cronFailed", reason: "unknown", target: "", detail: "socket closed", field: null, hint: null };
    await refuse("save_cron_job", error);
    await answer("list_cron_jobs", listing(job("/a")));
    const outcome = await cut;
    if (outcome.status !== "uncertain") throw new Error(outcome.status);
    expect(outcome.error).toEqual(error);
    const twin = job("/a --new", "0 3 * * *", { id: "user:twin" });
    const written = job("/a --new", "0 3 * * *", { id: "user:written" });
    // Такая же строка, стоявшая там и раньше, записи не доказывает.
    expect(landedJob([job("/a"), twin], outcome.save)).toBeNull();
    expect(landedJob([twin, written], outcome.save)?.id).toBe("user:written");
    expect(landedJob([job("/a --new", "0 3 * * *", { id: "user:off", enabled: false })], outcome.save)).toBeNull();
  });

  it("asks for the next runs by the clock and the program of this server", async () => {
    const { forecastSchedule } = await setup();
    const wanted = forecastSchedule("a", "@daily");
    await settle();
    expect(await answer("forecast_cron_schedule", { runs: [] })).toMatchObject({ schedule: "@daily", program: "debian", clock: "2026-12-24T12:00:00+03:00", elapsed: 0 });
    await wanted;
  });
});
