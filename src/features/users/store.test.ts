/**
 * Проверки хранилища и действий экрана пользователей: чьи это данные, согласие
 * на опасное изменение и куда попадает итог.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountGroup, AccountList, AccountLogins, AccountUser } from "@/shared/api/models";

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

/** Обычный местный пользователь. */
function user(name: string, change: Partial<AccountUser> = {}): AccountUser {
  return {
    name, uid: 1001, gid: 1001, home: `/home/${name}`, shell: "/bin/sh", shellState: "login", primaryGroup: name, supplementaryGroups: [],
    lastLogin: { status: "unknown" }, system: false, local: true, protection: null, ...change,
  };
}
const crew: AccountGroup = { name: "crew", gid: 1005, members: [], primaryOf: [], system: false, local: true };

/** Список с этими пользователями и одной группой. */
function found(users: AccountUser[]): AccountList {
  return { users, groups: [crew], shells: ["/bin/sh"], active: "admin", canChangeShell: true };
}
/** Состояние входа: у всех пароль. */
const open: AccountLogins = { status: "read", logins: [{ name: "ann", state: "open", passwordLocked: false, expired: false, expiresOn: null }] };
const rejected: AccountLogins = { status: "unknown", reason: "passwordRejected", detail: "" };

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

/** Чистые модули и подключённые серверы `a` и `b`; на экране пользователи сервера `a`. */
async function setup(users: AccountUser[] = [user("ann"), user("admin", { uid: 1000, supplementaryGroups: ["ops"], protection: "active" })]) {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { operations } = await import("@/shared/api/operations");
  const { setLanguage } = await import("@/shared/i18n");
  const { useAccounts } = await import("./store");
  const actions = await import("./actions");
  const confirm = await import("@/shared/ui/confirm");
  setLanguage("ru");
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  const store = useAccounts();
  store.enter("a");
  const reading = store.refresh("a", true);
  await settle();
  await answer("read_accounts", found(users));
  await answer("read_account_logins", open);
  await reading;
  const state = () => store.stateOf("a");
  /** Отвечает на оба чтения, которыми кончается изменение. */
  const reread = async (next = users) => {
    await answer("read_accounts", found(next));
    await answer("read_account_logins", open);
  };
  return { store, operations, ...sessions, ...actions, ...confirm, state, reread, notice: () => state().notice?.text.join(" ") ?? "" };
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

describe("accounts store", () => {
  it("keeps the search, the tab and the choice of every server apart", async () => {
    const { store, state } = await setup();
    store.show("a", { query: "ann", tab: "groups", filter: "all" });
    store.select("a", "users", "ann");
    store.select("a", "groups", "crew");
    const reading = store.read("b", false);
    await settle();
    await answer("read_accounts", found([user("bob")]), "b");
    await reading;
    expect(state()).toMatchObject({ query: "ann", tab: "groups", filter: "all", selected: { users: "ann", groups: "crew" } });
    expect(state().list?.users).toHaveLength(2);
    expect(store.stateOf("b")).toMatchObject({ query: "", tab: "users", selected: { users: null, groups: null } });
  });

  it("drops the answers of a closed session and forgets the server", async () => {
    const { store, state, closeSession } = await setup();
    void store.refresh("a", true);
    await settle();
    const [list, logins] = [waiting("read_accounts"), waiting("read_account_logins")];
    await closeSession("a");
    list.answer(found([]));
    logins.answer(open);
    await settle();
    expect(state()).toMatchObject({ list: null, logins: null, readAt: null });
  });

  it("keeps what was read when the next reading fails", async () => {
    const { store, state } = await setup();
    void store.refresh("a", true);
    await settle();
    await refuse("read_accounts", { kind: "message", message: "timed out" });
    await refuse("read_account_logins", { kind: "message", message: "sudo broke" });
    expect(state().list?.users).toHaveLength(2);
    expect(state().logins).toEqual(open);
    expect(state().error).toEqual({ kind: "message", message: "timed out" });
    expect(state().loginsError).toEqual({ kind: "message", message: "sudo broke" });
  });

  it("reads the list even when nobody may see who can sign in", async () => {
    const { store, state } = await setup();
    void store.refresh("a", true);
    await settle();
    await answer("read_account_logins", rejected);
    await answer("read_accounts", found([user("new")]));
    expect(state().logins).toEqual(rejected);
    expect(state().list?.users[0]?.name).toBe("new");
  });

  it("forgets the choice of a user who is gone", async () => {
    const { store, state } = await setup();
    store.select("a", "users", "ann");
    void store.read("a", true);
    await settle();
    await answer("read_accounts", found([user("bob")]));
    expect(state().selected.users).toBeNull();
  });
});

describe("account changes", () => {
  it("creates a user once, shows them and never puts the password in the operation", async () => {
    const { createUser, state, reread, notice, store, operations } = await setup();
    store.show("a", { query: "zzz", filter: "system" });
    const input = { name: "new", home: "", shell: "", groups: [], password: "Secret-1x" };
    const creating = createUser("a", input);
    await settle();
    expect(JSON.stringify(operations.value)).not.toContain("Secret");
    expect(await answer("create_account", { status: "done" })).toMatchObject({ input });
    await reread([user("ann"), user("new")]);
    expect((await creating).status).toBe("done");
    expect(sent("create_account")).toBe(1);
    expect(state()).toMatchObject({ query: "", filter: "all", selected: { users: "new" }, acting: false });
    expect(notice()).toContain("создан");
    expect(JSON.stringify(operations.value)).not.toContain("Secret");
  });

  it("tells a user for keys only that the key is still to come", async () => {
    const { createUser, reread, notice } = await setup();
    const creating = createUser("a", { name: "new", home: "", shell: "", groups: [], password: null });
    await settle();
    await answer("create_account", { status: "done" });
    await reread();
    await creating;
    expect(notice()).toContain("authorized_keys");
  });

  it("asks before root access is given up and sends the consent only after it", async () => {
    const { changeGroups, state, openConfirm, reread } = await setup();
    const admin = state().list?.users[1] ?? user("admin");
    const changing = changeGroups("a", admin, []);
    await settle();
    expect(await answer("change_account_groups", { status: "adminAccessAtRisk", groups: ["ops"] })).toMatchObject({ expected: ["ops"], groups: [], acceptAdminLoss: false });
    expect(openConfirm.value?.danger).toBe(true);
    expect(openConfirm.value?.text.join(" ")).toContain("ops");
    openConfirm.value?.answer(true);
    await settle();
    expect(await answer("change_account_groups", { status: "done" })).toMatchObject({ acceptAdminLoss: true });
    await reread();
    expect((await changing).status).toBe("done");
  });

  it("changes nothing when the consent is refused", async () => {
    const { changePassword, state, openConfirm } = await setup();
    const changing = changePassword("a", state().list?.users[1] ?? user("admin"), "Secret-1x");
    await settle();
    await answer("set_account_password", { status: "ownPassword" });
    openConfirm.value?.answer(false);
    expect((await changing).status).toBe("declined");
    expect(sent("set_account_password")).toBe(1);
    expect(state()).toMatchObject({ acting: false, notice: null });
  });

  it("does not ask about a server that is no longer on the screen", async () => {
    const { changeGroups, state, store, openConfirm, operations } = await setup();
    const changing = changeGroups("a", state().list?.users[1] ?? user("admin"), []);
    await settle();
    store.leave("a");
    await answer("change_account_groups", { status: "adminAccessAtRisk", groups: ["ops"] });
    await changing;
    expect(openConfirm.value).toBeNull();
    expect(operations.value.results.some((result) => result.serverId === "a" && result.message?.includes("требует согласия"))).toBe(true);
  });

  it("locks after a question and names the reason of a refusal on the screen", async () => {
    const { lockUser, openConfirm, reread, notice, state } = await setup();
    const declined = lockUser("a", user("ann"), null);
    await settle();
    openConfirm.value?.answer(false);
    await declined;
    expect(sent("set_account_lock")).toBe(0);
    const locking = lockUser("a", user("ann"), null);
    await settle();
    openConfirm.value?.answer(true);
    await settle();
    expect(tauri.invoke.mock.calls.find(([name]) => name === "set_account_lock")?.[1]).toMatchObject({ name: "ann", uid: 1001, locked: true });
    await refuse("set_account_lock", { kind: "accountFailed", reason: "changed", target: "ann", detail: "" });
    await reread();
    await locking;
    expect(notice()).toContain("ann уже не такой");
    expect(state().notice?.failed).toBe(true);
  });

  it("does not send a refused sudo password again after a refused change", async () => {
    const { unlockUser, store, state } = await setup();
    void store.readLogins("a");
    await settle();
    await answer("read_account_logins", rejected);
    const before = sent("read_account_logins");
    const unlocking = unlockUser("a", user("ann"));
    await settle();
    await refuse("set_account_lock", { kind: "accountFailed", reason: "passwordRejected", target: "", detail: "" });
    await answer("read_accounts", found([user("ann")]));
    await unlocking;
    expect(sent("read_account_logins")).toBe(before);
    expect(state().logins).toEqual(rejected);
    // Изменение прошло: root доступен, и состояние входа читается снова.
    const again = unlockUser("a", user("ann"));
    await settle();
    await answer("set_account_lock", { status: "done" });
    await answer("read_accounts", found([user("ann")]));
    await answer("read_account_logins", open);
    await again;
    expect(state().logins).toEqual(open);
  });

  it("recalls the saved password of root too when the app is connected as root", async () => {
    const { changePassword, store, openConfirm, reread, notice } = await setup();
    const root = user("root", { uid: 0, protection: "root" });
    void store.read("a", true);
    await settle();
    await answer("read_accounts", { ...found([root]), active: "root" });
    const changing = changePassword("a", root, "Secret-1x");
    await settle();
    await answer("set_account_password", { status: "ownPassword" });
    openConfirm.value?.answer(true);
    await settle();
    await answer("set_account_password", { status: "done" });
    await reread([root]);
    await changing;
    expect(notice()).toContain("свойствах сервера");
  });

  it("keeps the second change waiting for the first", async () => {
    const { unlockUser, createGroup, reread } = await setup();
    const unlocking = unlockUser("a", user("ann"));
    await settle();
    expect((await createGroup("a", "web")).status).toBe("busy");
    await answer("set_account_lock", { status: "keyOnly" });
    await reread();
    await unlocking;
    expect(sent("create_account_group")).toBe(0);
  });

  it("sends the user of the plan with a separate consent to erase", async () => {
    const { planRemoval, removeUser, reread, notice } = await setup();
    const planning = planRemoval("a", user("ann"));
    await settle();
    const plan = { name: "ann", uid: 1001, home: "/home/ann", homeKept: null, homeSharedWith: null, crontab: false };
    await answer("plan_account_removal", plan);
    expect(await planning).toEqual(plan);
    const removing = removeUser("a", plan, false);
    await settle();
    expect(await answer("remove_account", { status: "homeKept", path: "/home/ann", reason: "mounted", detail: "" })).toMatchObject({ name: "ann", uid: 1001, home: "/home/ann", eraseHome: false });
    await reread([]);
    await removing;
    expect(notice()).toMatch(/удалён, но каталог \/home\/ann остался/u);
  });
});
