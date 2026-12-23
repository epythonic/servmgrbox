/** Проверки прослойки старых экранов над очередью операций: чем занят экран и что отменяет уход с него. */
import { beforeEach, describe, expect, it, vi } from "vitest";

const tauri = vi.hoisted(() => ({ invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

/** Команды к серверу, на которые бэкенд ещё не ответил: способ ответить на каждую. */
let pending: { command: string; answer: (value: unknown) => void; fail: (error: unknown) => void }[] = [];

/** Клиент старого окна с чистой очередью операций. */
async function setup() {
  vi.resetModules();
  const { createCommandClient, OperationCancelledError } = await import("./command-client");
  const epochs = new Map<string, number>();
  const options = { onRemoteOperationSuccess: vi.fn(), onInterrupted: vi.fn(), render: vi.fn(), connectionEpoch: (serverId: string) => epochs.get(serverId) ?? 0 };
  /** Пользователь отключился от сервера. */
  const disconnect = (serverId: string): void => { epochs.set(serverId, (epochs.get(serverId) ?? 0) + 1); };
  return { ...createCommandClient(options), ...options, disconnect, OperationCancelledError };
}

/** Просьбы об отмене, ушедшие на бэкенд. */
const cancelled = () => tauri.invoke.mock.calls.filter(([command]) => command === "cancel_operation").length;

describe("command client of the old screens", () => {
  beforeEach(() => {
    pending = [];
    tauri.invoke.mockReset();
    tauri.invoke.mockImplementation((command) => (command === "cancel_operation"
      ? Promise.resolve(null)
      : new Promise((answer, fail) => { pending.push({ command, answer, fail }); })));
  });

  it("is busy with its read or with an action of the shown server, but not with long work", async () => {
    const { invokeCommand, screenOperation } = await setup();
    void invokeCommand("upload_path", { serverId: "a" });
    void invokeCommand("package_action", { serverId: "a" });
    expect(screenOperation("a")).toBeNull();

    void invokeCommand("service_action", { serverId: "a" });
    expect(screenOperation("a")).toMatchObject({ command: "service_action", label: "Applying the service action…" });
    expect(screenOperation("b")).toBeNull();

    void invokeCommand("get_services", { serverId: "b" }).catch(() => undefined);
    expect(screenOperation("b")).toMatchObject({ command: "get_services" });
    expect(screenOperation("a")).toMatchObject({ command: "get_services" });
  });

  it("marks a server as connected only if it was not disconnected while the command ran", async () => {
    const { invokeCommand, onRemoteOperationSuccess, disconnect } = await setup();
    const kept = invokeCommand("service_action", { serverId: "a" });
    pending[0]?.answer("ok");
    await kept;
    expect(onRemoteOperationSuccess).toHaveBeenCalledTimes(1);

    const outlived = invokeCommand("package_action", { serverId: "a" });
    disconnect("a");
    pending[1]?.answer("ok");
    await expect(outlived).resolves.toBe("ok");
    expect(onRemoteOperationSuccess).toHaveBeenCalledTimes(1);
  });

  it("cancels only the read of the screen when the user moves on", async () => {
    const { invokeCommand, cancelCurrentOperation, screenOperation, render, OperationCancelledError } = await setup();
    void invokeCommand("service_action", { serverId: "a" });
    cancelCurrentOperation();
    expect(cancelled()).toBe(0);
    expect(render).toHaveBeenCalledTimes(1);
    expect(render).toHaveBeenLastCalledWith("a");

    const list = invokeCommand("get_services", { serverId: "a" });
    cancelCurrentOperation("another-operation");
    expect(cancelled()).toBe(0);
    cancelCurrentOperation();
    expect(cancelled()).toBe(1);
    expect(screenOperation("a")).toMatchObject({ command: "service_action" });
    pending.find((call) => call.command === "get_services")?.answer([]);
    await expect(list).rejects.toBeInstanceOf(OperationCancelledError);
  });

  it("marks the server connected after a command and reloads the screen after an interruption", async () => {
    const { invokeCommand, onRemoteOperationSuccess, onInterrupted } = await setup();
    const read = invokeCommand("get_services", { serverId: "a" });
    pending[0]?.answer([]);
    await read;
    expect(onRemoteOperationSuccess).toHaveBeenCalledWith("a");

    const restart = invokeCommand("service_action", { serverId: "a" });
    pending[1]?.fail({ kind: "cancelled", message: "Operation cancelled" });
    await expect(restart).rejects.toMatchObject({ outcome: "interrupted" });
    expect(onInterrupted).toHaveBeenCalledWith("a");

    const save = invokeCommand("write_remote_file", { serverId: "a" });
    pending[2]?.fail({ kind: "cancelled", message: "Operation cancelled" });
    await expect(save).rejects.toMatchObject({ outcome: "cancelled" });
    expect(onInterrupted).toHaveBeenCalledTimes(1);
  });

  it("runs a local command at once, outside the queue", async () => {
    const { invokeCommand, screenOperation, render } = await setup();
    const state = invokeCommand("get_state");
    expect(screenOperation(null)).toBeNull();
    expect(render).not.toHaveBeenCalled();
    pending[0]?.answer({ servers: [] });
    await expect(state).resolves.toEqual({ servers: [] });
    expect(tauri.invoke).toHaveBeenCalledWith("get_state", undefined);
  });
});
