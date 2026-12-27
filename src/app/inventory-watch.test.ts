/** Проверки чтения описи после подключения: один раз за сеанс, по одной части, до отключения. */
import { createPinia, setActivePinia } from "pinia";
import { effectScope, nextTick, type EffectScope } from "vue";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { inventoryParts } from "@/features/inventory/search";
import type { InventoryPart, InventoryRecord } from "@/shared/api/models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

let scope: EffectScope | undefined;
/** Начало сеанса, которое назовёт следующее подключение. */
let login = 0;
/** Что ответит чтение части. */
let answer: (part: InventoryPart) => Promise<unknown>;

/** Части, которые просили прочитать, по порядку. */
const asked = (): unknown[] => tauri.invoke.mock.calls.filter(([command]) => command === "read_inventory_part").map(([, args]) => args?.part);

/** Прочитанная часть без содержимого. */
const read = (part: InventoryPart): Promise<unknown> => Promise.resolve({ serverId: "a", part, readAt: 1, asRoot: false, complete: true, content: null, failure: null } satisfies InventoryRecord);

/** Чистые модули и открытая вкладка подключённого сервера `a`. */
async function setup() {
  vi.resetModules();
  setActivePinia(createPinia());
  const sessions = await import("@/shared/api/sessions");
  const { useWorkspace } = await import("./workspace");
  const { useServers } = await import("@/features/servers/store");
  const { useInventory } = await import("@/features/inventory/store");
  const { inventoryDelayMs, useInventoryWatch } = await import("./inventory-watch");
  useServers().put({ id: "a", name: "a", host: "a", username: "root", port: 22, authMethod: "password", tags: [], notes: "", card: { responsible: "", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }, favorite: false, createdAt: "", updatedAt: "" });
  useWorkspace().openTab("a");
  scope = effectScope();
  scope.run(useInventoryWatch);
  await sessions.openSession("a");
  await nextTick();
  return { sessions, inventory: useInventory(), delay: inventoryDelayMs };
}

beforeEach(() => {
  vi.useFakeTimers();
  login = 0;
  answer = read;
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation((command, args) => {
    if (command === "connect_server") return Promise.resolve({ serverId: args?.serverId, connectedAt: `login ${++login}`, capabilities: {} });
    if (command === "read_inventory_part") return answer(inventoryParts.find((part) => part === args?.part) ?? "system");
    return Promise.resolve(null);
  });
});

afterEach(() => {
  scope?.stop();
  scope = undefined;
  vi.useRealTimers();
});

describe("the inventory after a connection", () => {
  it("is read once in a session, part after part and never as root", async () => {
    const { sessions, inventory, delay } = await setup();
    expect(asked()).toEqual([]);
    await vi.advanceTimersByTimeAsync(delay);
    expect(asked()).toEqual(["system", "sites", "containers", "services", "ports"]);
    expect(tauri.invoke.mock.calls.filter(([command]) => command === "read_inventory_part").every(([, args]) => args?.asRoot === false)).toBe(true);
    expect(inventory.recordsOf("a")).toHaveLength(5);
    await vi.advanceTimersByTimeAsync(3_600_000);
    expect(asked()).toHaveLength(5);

    sessions.closeSession("a");
    await sessions.openSession("a");
    await vi.advanceTimersByTimeAsync(delay);
    expect(asked()).toHaveLength(10);
  });

  it("stops with the session and keeps what was read", async () => {
    let release: (() => void) | undefined;
    answer = (part) => (part === "containers" ? new Promise((resolve) => { release = () => { void read(part).then(resolve); }; }) : read(part));
    const { sessions, inventory, delay } = await setup();
    await vi.advanceTimersByTimeAsync(delay);
    expect(asked()).toEqual(["system", "sites", "containers"]);
    sessions.closeSession("a");
    await nextTick();
    release?.();
    await vi.advanceTimersByTimeAsync(delay);
    expect(asked()).toEqual(["system", "sites", "containers"]);
    expect(inventory.recordsOf("a").map(({ part }) => part)).toEqual(["system", "sites"]);
  });

  it("gives way to the reading as root and goes on after it", async () => {
    /** Ответы, которых ждут, по порядку вопросов. */
    const waiting: (() => void)[] = [];
    let slow = true;
    answer = (part) => (part === "sites" && slow ? new Promise((resolve) => { waiting.push(() => { resolve({ serverId: "a", part, readAt: Date.now(), asRoot: true, complete: true, content: null, failure: null } satisfies InventoryRecord); }); }) : read(part));
    const { inventory, delay } = await setup();
    await vi.advanceTimersByTimeAsync(delay);
    expect(asked()).toEqual(["system", "sites"]);
    const pressed = inventory.read("a", "sites", true);
    await vi.advanceTimersByTimeAsync(delay);
    waiting[0]?.();
    await vi.advanceTimersByTimeAsync(delay);
    expect(asked()).toEqual(["system", "sites", "sites"]);
    slow = false;
    waiting[1]?.();
    await expect(pressed).resolves.toBeUndefined();
    await vi.advanceTimersByTimeAsync(delay);
    expect(asked()).toEqual(["system", "sites", "sites", "containers", "services", "ports"]);
    expect(inventory.recordsOf("a").find(({ part }) => part === "sites")?.asRoot).toBe(true);
  });

  it("does not go on after a lost connection", async () => {
    answer = () => Promise.reject(Object.assign(new Error("lost"), { kind: "message", message: "lost" }));
    const { delay } = await setup();
    await vi.advanceTimersByTimeAsync(delay);
    expect(asked()).toEqual(["system"]);
  });

  it("ends the session when the login was rejected", async () => {
    answer = () => Promise.reject(Object.assign(new Error("rejected"), { kind: "connectionFailed", step: "authentication", server: "a", host: "a", port: 22, detail: "", target: null, login: null }));
    const { sessions, delay } = await setup();
    await vi.advanceTimersByTimeAsync(delay);
    expect(sessions.sessionOf("a")?.state).toBe("failed");
    expect(asked()).toEqual(["system"]);
  });
});
