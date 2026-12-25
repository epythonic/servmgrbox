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
  const { sessionOf } = await import("../shared/api/sessions");
  const options = { onInterrupted: vi.fn(), render: vi.fn() };
  return { ...createCommandClient(options), ...options, sessionOf, OperationCancelledError };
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
    void invokeCommand("run_package_change", { serverId: "a" });
    expect(screenOperation("a")).toBeNull();

    void invokeCommand("signal_process", { serverId: "a" });
    expect(screenOperation("a")).toMatchObject({ command: "signal_process", label: "Applying the process action…" });
    expect(screenOperation("b")).toBeNull();

    void invokeCommand("list_services", { serverId: "b" }).catch(() => undefined);
    expect(screenOperation("b")).toMatchObject({ command: "list_services" });
    expect(screenOperation("a")).toMatchObject({ command: "list_services" });
  });

  it("does not open the session of a server by finishing a command", async () => {
    // Команда, начатая до отключения, доходит до конца по своему соединению,
    // но её успех не значит, что сервер снова подключён: сеанс открывает
    // только просьба пользователя.
    const { invokeCommand, sessionOf } = await setup();
    const outlived = invokeCommand("run_package_change", { serverId: "a" });
    pending[0]?.answer("ok");
    await expect(outlived).resolves.toBe("ok");
    expect(sessionOf("a")).toBeNull();
  });

  it("cancels only the read of the screen when the user moves on", async () => {
    const { invokeCommand, cancelCurrentOperation, screenOperation, render, OperationCancelledError } = await setup();
    void invokeCommand("signal_process", { serverId: "a" });
    cancelCurrentOperation();
    expect(cancelled()).toBe(0);
    expect(render).toHaveBeenCalledTimes(1);
    expect(render).toHaveBeenLastCalledWith("a");

    const list = invokeCommand("list_services", { serverId: "a" });
    cancelCurrentOperation("another-operation");
    expect(cancelled()).toBe(0);
    cancelCurrentOperation();
    expect(cancelled()).toBe(1);
    expect(screenOperation("a")).toMatchObject({ command: "signal_process" });
    pending.find((call) => call.command === "list_services")?.answer([]);
    await expect(list).rejects.toBeInstanceOf(OperationCancelledError);
  });

  it("reloads the screen after an interruption", async () => {
    const { invokeCommand, onInterrupted } = await setup();
    const restart = invokeCommand("signal_process", { serverId: "a" });
    pending[0]?.fail({ kind: "cancelled", message: "Operation cancelled" });
    await expect(restart).rejects.toMatchObject({ outcome: "interrupted" });
    expect(onInterrupted).toHaveBeenCalledWith("a");

    const save = invokeCommand("write_remote_file", { serverId: "a" });
    pending[1]?.fail({ kind: "cancelled", message: "Operation cancelled" });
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
