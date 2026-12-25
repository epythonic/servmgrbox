/**
 * Проверки хранилища и действий экрана «Файрвол»: чьи это данные, согласие на
 * опасное изменение и куда попадает итог.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Firewall, FirewallRule, FirewallState, NewFirewallRule } from "@/shared/api/models";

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

/** Разрешение этого порта для всех. */
function rule(ports: string, change: Partial<FirewallRule> = {}): FirewallRule {
  return {
    id: `allow ${ports}/tcp`, comment: null, action: "allow", direction: "in", ports, protocol: "tcp", service: null, source: null, destination: null,
    interface: null, scope: "both", parsed: true, removable: true, opensSsh: ports === "22", ...change,
  };
}

/** Прочитанный UFW с этими правилами. */
function found(rules: FirewallRule[], change: Partial<Firewall> = {}): FirewallState {
  const ids = rules.filter((item) => item.opensSsh).map((item) => item.id);
  return {
    status: "read",
    firewall: {
      provider: "ufw", other: false, enabled: true, unlisted: "deny", zone: null, rules,
      ssh: { port: 22, source: "connection", access: ids.length ? { kind: "rules", ids } : { kind: "closed" } }, ...change,
    },
  };
}
const wanted: NewFirewallRule = { effect: "deny", port: 22, protocol: "tcp", source: null };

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

/** Чистые модули и подключённые серверы `a` и `b`; на экране файрвол сервера `a`. */
async function setup(first: FirewallState) {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { operations } = await import("@/shared/api/operations");
  const { setLanguage } = await import("@/shared/i18n");
  const { knownFirewall, useFirewall } = await import("./store");
  const actions = await import("./actions");
  const confirm = await import("@/shared/ui/confirm");
  setLanguage("ru");
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  const store = useFirewall();
  store.enter("a");
  const reading = store.read("a", false);
  await settle();
  await answer("read_firewall", first);
  await reading;
  const state = () => store.stateOf("a");
  return { store, operations, knownFirewall, ...sessions, ...actions, ...confirm, state, notice: () => state().notice?.text.join(" ") ?? "" };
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

describe("firewall store", () => {
  it("keeps the rules, the search and the choice of every server apart", async () => {
    const { store, state, knownFirewall } = await setup(found([rule("22"), rule("80")]));
    store.search("a", "80");
    store.select("a", "allow 80/tcp");
    const reading = store.read("b", false);
    await settle();
    await answer("read_firewall", found([rule("443")]), "b");
    await reading;
    expect(state()).toMatchObject({ query: "80", selected: "allow 80/tcp" });
    expect(knownFirewall(state())?.rules).toHaveLength(2);
    expect(store.stateOf("b")).toMatchObject({ query: "", selected: null });
  });

  it("drops the answer of a closed session and forgets the server", async () => {
    const { store, state, closeSession } = await setup(found([rule("22")]));
    void store.read("a", true);
    await settle();
    closeSession("a");
    await answer("read_firewall", found([rule("80")]));
    expect(state().found).toBeNull();
  });

  it("does not take an unknown state for a firewall that is off", async () => {
    const { state, knownFirewall } = await setup({ status: "unknown", installed: ["ufw"], reason: "needsRoot", detail: "" });
    expect(knownFirewall(state())).toBeNull();
    expect(state().found?.status).toBe("unknown");
  });

  it("keeps the rules when a later read fails, and drops a choice that is gone", async () => {
    const { store, state, knownFirewall } = await setup(found([rule("22"), rule("80")]));
    store.select("a", "allow 80/tcp");
    void store.read("a", true);
    await settle();
    await refuse("read_firewall", { kind: "message", message: "timed out" });
    expect(knownFirewall(state())?.rules).toHaveLength(2);
    expect(state()).toMatchObject({ error: { message: "timed out" }, selected: "allow 80/tcp" });
    void store.read("a", true);
    await settle();
    await answer("read_firewall", found([rule("22")]));
    expect(state()).toMatchObject({ error: null, selected: null });
  });
});

describe("adding a rule", () => {
  it("selects the rule and tells the outcome once the list is read again", async () => {
    const { addRule, store, state, notice } = await setup(found([rule("22")]));
    store.search("a", "nothing");
    const adding = addRule("a", { ...wanted, effect: "allow", port: 80 });
    await settle();
    expect(state().acting).toBe(true);
    expect(await answer("add_firewall_rule", { status: "done", id: "allow 80/tcp", shadowed: false })).toMatchObject({ acceptSshRisk: false });
    await answer("read_firewall", found([rule("22"), rule("80")]));
    expect((await adding).status).toBe("done");
    expect(state()).toMatchObject({ acting: false, query: "", selected: "allow 80/tcp" });
    expect(notice()).toBe("Правило добавлено.");
  });

  it("does not call a rule that was already there a success", async () => {
    const { addRule, state, notice } = await setup(found([rule("22"), rule("80")]));
    const adding = addRule("a", { ...wanted, effect: "allow", port: 80 });
    await settle();
    await answer("add_firewall_rule", { status: "alreadyPresent", id: "allow 80/tcp" });
    await answer("read_firewall", found([rule("22"), rule("80")]));
    await adding;
    expect(state().selected).toBe("allow 80/tcp");
    expect(notice()).toContain("уже есть");
  });

  it("denies the SSH port only after a dangerous question", async () => {
    const { addRule, openConfirm } = await setup(found([rule("22")]));
    const adding = addRule("a", wanted);
    await settle();
    await answer("add_firewall_rule", { status: "needsConsent", sshPort: 22 });
    expect(openConfirm.value).toMatchObject({ danger: true, confirmLabel: "Запретить порт 22" });
    openConfirm.value?.answer(false);
    await settle();
    await answer("read_firewall", found([rule("22")]));
    expect(await adding).toEqual({ status: "declined" });
    expect(sent("add_firewall_rule")).toBe(1);
  });

  it("sends the consent and leaves a rolled back change to the form", async () => {
    const { addRule, openConfirm, state } = await setup(found([rule("22")]));
    const adding = addRule("a", wanted);
    await settle();
    await answer("add_firewall_rule", { status: "needsConsent", sshPort: 22 });
    openConfirm.value?.answer(true);
    await settle();
    expect(await answer("add_firewall_rule", { status: "rolledBack", reason: "timed out" })).toMatchObject({ acceptSshRisk: true });
    await answer("read_firewall", found([rule("22")]));
    expect((await adding).status).toBe("rolledBack");
    expect(state().notice).toBeNull();
  });

  it("keeps an error for the form", async () => {
    const { addRule, failureLines } = await setup(found([rule("22")]));
    const adding = addRule("a", wanted);
    await settle();
    await refuse("add_firewall_rule", { kind: "firewallFailed", reason: "rejected", target: "", detail: "ERROR: Bad port" });
    await answer("read_firewall", found([rule("22")]));
    const outcome = await adding;
    expect(outcome.status === "failed" && failureLines(outcome.error)).toEqual(["Файрвол отклонил команду. Ничего не изменено.", "Сообщение сервера: ERROR: Bad port"]);
  });

  it("reports the outcome with the name of its server after the screen is left", async () => {
    const { addRule, store, operations, openConfirm } = await setup(found([rule("22")]));
    const adding = addRule("a", wanted);
    await settle();
    store.leave("a");
    await answer("add_firewall_rule", { status: "needsConsent", sshPort: 22 });
    await adding;
    expect(openConfirm.value).toBeNull();
    const told = operations.value.results.find((result) => JSON.stringify(result).includes("требует согласия"));
    expect(told?.serverId).toBe("a");
  });
});

describe("removing a rule", () => {
  it("sends nothing when the question is refused", async () => {
    const { removeRule, openConfirm } = await setup(found([rule("22"), rule("80")]));
    const removal = removeRule("a", rule("80"));
    expect(openConfirm.value?.danger).toBe(false);
    openConfirm.value?.answer(false);
    await removal;
    expect(sent("remove_firewall_rule")).toBe(0);
  });

  it("asks again when the server says that SSH would be closed", async () => {
    const twin = rule("22", { id: "allow 22" });
    const { removeRule, openConfirm, notice } = await setup(found([rule("22"), twin]));
    const removal = removeRule("a", rule("22"));
    expect(openConfirm.value?.danger).toBe(false);
    openConfirm.value?.answer(true);
    await settle();
    expect(await answer("remove_firewall_rule", { status: "needsConsent", sshPort: 22 })).toMatchObject({ id: "allow 22/tcp", acceptSshRisk: false });
    await answer("read_firewall", found([rule("22")]));
    expect(openConfirm.value?.danger).toBe(true);
    openConfirm.value?.answer(true);
    await settle();
    expect(await answer("remove_firewall_rule", { status: "rolledBack", reason: "timed out" })).toMatchObject({ acceptSshRisk: true });
    await answer("read_firewall", found([rule("22")]));
    await removal;
    expect(notice()).toContain("правила прежние");
  });

  it("shows the new list when the rule is already gone", async () => {
    const { removeRule, openConfirm, state, knownFirewall, notice } = await setup(found([rule("22"), rule("80")]));
    const removal = removeRule("a", rule("80"));
    openConfirm.value?.answer(true);
    await settle();
    await refuse("remove_firewall_rule", { kind: "firewallFailed", reason: "changed", target: "allow 80/tcp", detail: "" });
    await answer("read_firewall", found([rule("22")]));
    await removal;
    expect(notice()).toContain("список устарел");
    expect(knownFirewall(state())?.rules).toHaveLength(1);
    expect(state().acting).toBe(false);
  });
});

describe("the power of the firewall", () => {
  const plan = { provider: "ufw", sshPort: 22, sshPortSource: "connection", ruleExists: true, ruleToAdd: null, rollbackSeconds: 90 };

  it("is switched on with the port the user was shown", async () => {
    const { enableFirewall, openConfirm, state, notice } = await setup(found([rule("22")], { enabled: false }));
    const enabling = enableFirewall("a");
    void enableFirewall("a");
    await settle();
    expect(sent("firewall_enable_plan")).toBe(1);
    await answer("firewall_enable_plan", plan);
    openConfirm.value?.answer(true);
    await settle();
    expect(await answer("enable_firewall", { status: "done" })).toMatchObject({ expectedSshPort: 22 });
    await answer("read_firewall", found([rule("22")]));
    await enabling;
    expect(notice()).toContain("Файрвол включён");
    expect(state().acting).toBe(false);
  });

  it("does not ask over another server", async () => {
    const { enableFirewall, openConfirm, store } = await setup(found([rule("22")], { enabled: false }));
    const enabling = enableFirewall("a");
    await settle();
    store.leave("a");
    await answer("firewall_enable_plan", plan);
    await enabling;
    expect(openConfirm.value).toBeNull();
    expect(sent("enable_firewall")).toBe(0);
  });

  it("is switched off after a question", async () => {
    const { disableFirewall, openConfirm, notice } = await setup(found([rule("22")]));
    const disabling = disableFirewall("a");
    openConfirm.value?.answer(true);
    await settle();
    await answer("disable_firewall", { status: "done" });
    await answer("read_firewall", found([rule("22")], { enabled: false }));
    await disabling;
    expect(notice()).toBe("Файрвол выключен.");
  });
});
