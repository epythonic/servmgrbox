/**
 * Проверки хранилища и действий экрана «SSH-ключи»: чьи это данные, что
 * переживает обновление, вопрос об удалении и куда попадает итог.
 */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AuthorizedKey, KeyList, KeyPreview } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

const capabilities = { distro: "Debian", packageManager: "apt-get", initSystem: "systemd", systemd: true, docker: false, podman: false, sudo: true, networkTool: "ss", journalctl: true, logread: false, cron: true, architecture: "x86_64", coreutilsVariant: "GNU", root: true };
const settings = { keyFiles: [".ssh/authorized_keys"], keyCommand: false, pubkey: true, keyAlone: true, password: false, strictModes: true, requiredRsaSize: 1024, algorithms: ["ssh-ed25519"] };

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

/** Рабочий ключ с этим комментарием. */
function key(comment: string, change: Partial<AuthorizedKey> = {}): AuthorizedKey {
  return {
    id: `id-${comment}`, kind: "ssh-ed25519", bits: 256, fingerprint: `SHA256:${comment}`, comment, options: "",
    limits: { from: null, command: null, expires: null, authority: false, restricted: false },
    unknownOptions: [], verdict: { kind: "works" }, sure: (change.verdict?.kind ?? "works") === "works", own: "no", ...change,
  };
}

/** Список с этими ключами. */
function listing(...keys: AuthorizedKey[]): KeyList {
  return { keys, program: "openssh", obstacle: null, otherLines: 0, hidden: 0, missing: false };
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

/** Чистые модули и подключённые серверы `a` и `b`; на экране ключи сервера `a`. */
async function setup(...keys: AuthorizedKey[]) {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { operations } = await import("@/shared/api/operations");
  const { setLanguage } = await import("@/shared/i18n");
  const { useKeys } = await import("./store");
  const actions = await import("./actions");
  const confirm = await import("@/shared/ui/confirm");
  setLanguage("ru");
  for (const serverId of ["a", "b"]) await sessions.openSession(serverId);
  const store = useKeys();
  store.enter("a");
  const reading = store.read("a", false);
  await settle();
  await answer("list_authorized_keys", listing(...keys));
  await reading;
  return { store, operations, ...sessions, ...actions, ...confirm, state: () => store.stateOf("a") };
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

describe("keys store", () => {
  it("keeps the list, the search and the choice of every server apart", async () => {
    const { store, state } = await setup(key("anna"));
    store.search("a", "an");
    store.select("a", "id-anna");
    const reading = store.read("b", false);
    await settle();
    await answer("list_authorized_keys", listing(key("boris")), "b");
    await reading;
    expect(state()).toMatchObject({ query: "an", selected: "id-anna" });
    expect(store.stateOf("b")).toMatchObject({ query: "", selected: null });
    expect(store.stateOf("b").list?.keys[0]?.comment).toBe("boris");
  });

  it("drops the answer of a closed session and forgets the server", async () => {
    const { store, state, closeSession } = await setup(key("anna"));
    void store.read("a", true);
    await settle();
    closeSession("a");
    await answer("list_authorized_keys", listing(key("late")));
    expect(state().list).toBeNull();
  });

  it("keeps the list when a later read fails and says so", async () => {
    const { store, state } = await setup(key("anna"));
    const error = { kind: "keyFailed", reason: "unreadable", target: "/root/.ssh/authorized_keys", detail: "" };
    const reading = store.read("a", true);
    await settle();
    await refuse("list_authorized_keys", error);
    await reading;
    expect(state().error).toEqual(error);
    expect(state().list?.keys.length).toBe(1);
  });

  it("reads the list again with the settings once they are known", async () => {
    const { store, state } = await setup(key("anna"));
    const reading = store.readSettings("a");
    void store.readSettings("a");
    await settle();
    expect(sent("read_key_settings")).toBe(1);
    await answer("read_key_settings", { status: "read", settings });
    expect(await answer("list_authorized_keys", listing(key("anna", { verdict: { kind: "algorithm" } })))).toMatchObject({ settings });
    await reading;
    expect(state().list?.keys[0]?.verdict.kind).toBe("algorithm");
    expect(state().readingSettings).toBe(false);
  });

  it("says that the settings are unknown when the first reading breaks", async () => {
    const { store, state } = await setup(key("anna"));
    void store.readSettings("a");
    await settle();
    await refuse("read_key_settings", { kind: "message", message: "Remote command timed out" });
    expect(state()).toMatchObject({ readingSettings: false, settings: { status: "unknown", reason: "failed", detail: "Remote command timed out" } });
  });

  it("does not forget the settings when reading them again fails", async () => {
    const { store, state } = await setup(key("anna"));
    void store.readSettings("a");
    await settle();
    await answer("read_key_settings", { status: "read", settings });
    await answer("list_authorized_keys", listing(key("anna")));
    void store.readSettings("a");
    await settle();
    await refuse("read_key_settings", { kind: "cancelled", message: "Operation cancelled" });
    expect(state()).toMatchObject({ readingSettings: false, settings: { status: "read" } });
  });
});

describe("removing a key", () => {
  it("sends nothing when the question is refused", async () => {
    const { removeKey, openConfirm, state } = await setup(key("anna"), key("boris"));
    const removal = removeKey("a", key("anna"));
    openConfirm.value?.answer(false);
    await removal;
    expect(sent("remove_authorized_key")).toBe(0);
    expect(state().acting.size).toBe(0);
  });

  it("asks one question and sends the dangers that were agreed to", async () => {
    const own = key("anna", { own: "yes" });
    const { removeKey, openConfirm, state } = await setup(own);
    const removal = removeKey("a", own);
    expect(openConfirm.value?.danger).toBe(true);
    openConfirm.value?.answer(true);
    await settle();
    expect(state().acting.has(own.id)).toBe(true);
    expect(await answer("remove_authorized_key", { status: "done" })).toMatchObject({ id: own.id, accepted: ["own", "last"], settings: null });
    await answer("list_authorized_keys", listing());
    await removal;
    expect(openConfirm.value).toBeNull();
    expect(state().acting.size).toBe(0);
  });

  it("asks again when the server finds more danger than the list showed", async () => {
    const { removeKey, openConfirm, state } = await setup(key("anna"), key("boris"));
    const removal = removeKey("a", key("anna"));
    expect(openConfirm.value?.danger).toBe(false);
    openConfirm.value?.answer(true);
    await settle();
    expect(await answer("remove_authorized_key", { status: "needsConsent", own: "no", last: true, doubtful: false, password: false })).toMatchObject({ accepted: [] });
    await answer("list_authorized_keys", listing(key("anna")));
    expect(openConfirm.value?.title).toContain("последний");
    expect(openConfirm.value?.text.join(" ")).toContain("закрыт");
    openConfirm.value?.answer(true);
    await settle();
    expect(await answer("remove_authorized_key", { status: "done" })).toMatchObject({ accepted: ["last"] });
    await answer("list_authorized_keys", listing());
    await removal;
    expect(state().list?.keys).toEqual([]);
  });

  it("does not ask when the screen is left while the list is read again", async () => {
    const { removeKey, openConfirm, store, operations } = await setup(key("anna"), key("boris"));
    const removal = removeKey("a", key("anna"));
    openConfirm.value?.answer(true);
    await settle();
    await answer("remove_authorized_key", { status: "needsConsent", own: "no", last: true, doubtful: false, password: null });
    store.leave("a");
    await settle();
    expect(openConfirm.value).toBeNull();
    await removal;
    expect(sent("remove_authorized_key")).toBe(1);
    expect(JSON.stringify(operations.value.results)).toContain("Ключ не удалён");
  });

  it("does not ask about one server over another", async () => {
    const { removeKey, openConfirm, store, operations } = await setup(key("anna"), key("boris"));
    const removal = removeKey("a", key("anna"));
    openConfirm.value?.answer(true);
    await settle();
    store.leave("a");
    await answer("remove_authorized_key", { status: "needsConsent", own: "no", last: true, doubtful: false, password: null });
    await removal;
    expect(openConfirm.value).toBeNull();
    expect(JSON.stringify(operations.value.results)).toContain("Ключ не удалён");
  });

  it("says that nothing was written when the file changed or the key is gone", async () => {
    for (const [status, words] of [["changed", "Ничего не записано"], ["notFound", "уже нет"]] as const) {
      const { removeKey, openConfirm, state } = await setup(key("anna"), key("boris"));
      const removal = removeKey("a", key("anna"));
      openConfirm.value?.answer(true);
      await settle();
      await answer("remove_authorized_key", { status });
      await answer("list_authorized_keys", listing(key("boris")));
      await removal;
      expect(state().notice?.text.join(" ")).toContain(words);
      expect(state().list?.keys.length).toBe(1);
    }
  });

  it("names a refusal and keeps the words of the server", async () => {
    const { removeKey, openConfirm, state } = await setup(key("anna"), key("boris"));
    const removal = removeKey("a", key("anna"));
    openConfirm.value?.answer(true);
    await settle();
    await refuse("remove_authorized_key", { kind: "keyFailed", reason: "noSpace", target: "/x", detail: "quota" });
    await answer("list_authorized_keys", listing(key("anna"), key("boris")));
    await removal;
    expect(state().notice).toEqual({ text: ["На сервере не хватило места. Ключи прежние.", "Сообщение сервера: quota"], failed: true });
  });
});

describe("adding a key", () => {
  const preview: KeyPreview = key("carol");
  const line = "ssh-ed25519 AAAA carol";

  it("chooses the line of the new key and of the one that was already there", async () => {
    for (const status of ["done", "alreadyPresent"] as const) {
      const { addKey, state, store } = await setup(key("anna"));
      store.search("a", "anna");
      const adding = addKey("a", ` ${line}\n`, preview);
      await settle();
      expect(await answer("add_authorized_key", { status, id: "id-carol" })).toMatchObject({ key: line });
      await answer("list_authorized_keys", listing(key("anna"), key("carol")));
      expect(await adding).toEqual({ status, id: "id-carol" });
      expect(state()).toMatchObject({ selected: "id-carol", query: "" });
      expect(state().notice?.failed).toBe(status === "done" ? undefined : false);
    }
  });

  it("hands a change, a refusal and a cancellation to the form", async () => {
    const { addKey, state } = await setup(key("anna"));
    const error = { kind: "keyFailed", reason: "readOnly", target: "/x", detail: "" };
    const cases: [() => Promise<unknown>, unknown][] = [
      [() => answer("add_authorized_key", { status: "changed" }), { status: "changed" }],
      [() => refuse("add_authorized_key", error), { status: "failed", error }],
      [() => refuse("add_authorized_key", { kind: "cancelled", message: "Operation cancelled" }), { status: "cancelled" }],
    ];
    for (const [reply, outcome] of cases) {
      const adding = addKey("a", line, preview);
      await settle();
      await reply();
      await answer("list_authorized_keys", listing(key("anna")));
      expect(await adding).toEqual(outcome);
      expect(state().notice).toBeNull();
    }
  });

  it("finds out by the list whether a write cut off by the connection went through", async () => {
    const error = { kind: "keyFailed", reason: "unknown", target: "/x", detail: "socket closed" };
    for (const landed of [true, false]) {
      const { addKey, state } = await setup(key("anna"));
      const adding = addKey("a", line, preview);
      await settle();
      await refuse("add_authorized_key", error);
      await answer("list_authorized_keys", landed ? listing(key("anna"), key("carol")) : listing(key("anna")));
      expect(await adding).toEqual(landed ? { status: "done", id: "id-carol" } : { status: "failed", error });
      expect(state().selected).toBe(landed ? "id-carol" : null);
      expect(sent("add_authorized_key")).toBe(landed ? 1 : 2);
    }
  });
});
