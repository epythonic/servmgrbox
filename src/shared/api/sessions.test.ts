/** Проверки сеансов серверов: одно подключение на сервер, причина сбоя, закрытие. */
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ServerCapabilities } from "./models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => undefined) }));

/** Модули с чистым состоянием: сеансы и очередь у приложения одни. */
async function load() {
  vi.resetModules();
  const sessions = await import("./sessions");
  const { OperationCancelledError } = await import("../lib/operation-queue");
  return { ...sessions, OperationCancelledError };
}

const capabilities: ServerCapabilities = { distro: "Alpine Linux v3.21", packageManager: "apk", initSystem: null, systemd: false, docker: false, podman: false, sudo: false, networkTool: "ss", journalctl: false, logread: true, cron: true, architecture: "x86_64", coreutilsVariant: "BusyBox", root: true };

/** Ответ бэкенда на подключение, которым управляет тест. */
function heldConnection() {
  let answer: (value: unknown) => void = () => undefined;
  let fail: (error: unknown) => void = () => undefined;
  tauri.invoke.mockImplementationOnce(() => new Promise((resolve, reject) => { answer = resolve; fail = reject; }));
  return {
    answer: (serverId: string) => { answer({ serverId, connectedAt: "2026-12-24T10:00:00Z", capabilities }); },
    fail: (error: unknown) => { fail(error); },
  };
}

/** Следующее подключение бэкенд примет сразу. */
function acceptNext(serverId: string): void {
  tauri.invoke.mockResolvedValueOnce({ serverId, connectedAt: "2026-12-24T10:00:00Z", capabilities });
}

/** Сколько раз интерфейс просил бэкенд подключиться. */
const connects = () => tauri.invoke.mock.calls.filter(([command]) => command === "connect_server").length;

describe("sessions", () => {
  beforeEach(() => {
    tauri.invoke.mockReset();
    tauri.invoke.mockResolvedValue(null);
  });

  it("connect once however many callers ask", async () => {
    const { openSession, sessionOf, isConnected, capabilitiesOf } = await load();
    const held = heldConnection();
    const first = openSession("a");
    const second = openSession("a");
    expect(sessionOf("a")).toEqual({ state: "connecting" });
    expect(isConnected("a")).toBe(false);
    expect(connects()).toBe(1);
    held.answer("a");
    await expect(first).resolves.toEqual(capabilities);
    await expect(second).resolves.toEqual(capabilities);
    expect(sessionOf("a")).toMatchObject({ state: "connected", capabilities });
    expect(capabilitiesOf("a")).toEqual(capabilities);
    // Открытый сеанс возвращается без обращения к бэкенду.
    await expect(openSession("a")).resolves.toEqual(capabilities);
    expect(connects()).toBe(1);
    expect(sessionOf("b")).toBeNull();
  });

  it("keep the reason of a failure and do not stay connecting", async () => {
    const { openSession, sessionOf, isConnected, capabilitiesOf } = await load();
    const held = heldConnection();
    const failure = { kind: "connectionFailed", step: "authentication", server: "a", host: "10.0.0.1", port: 22, detail: "denied", target: null, message: "rejected" };
    const attempt = openSession("a");
    held.fail(failure);
    await expect(attempt).rejects.toBe(failure);
    expect(sessionOf("a")).toEqual({ state: "failed", failure });
    expect(isConnected("a")).toBe(false);
    expect(capabilitiesOf("a")).toBeNull();
    // Новая попытка стирает причину и снова обращается к бэкенду.
    const again = heldConnection();
    const retry = openSession("a");
    expect(sessionOf("a")).toEqual({ state: "connecting" });
    again.answer("a");
    await retry;
    expect(sessionOf("a")).toMatchObject({ state: "connected" });
    expect(connects()).toBe(2);
  });

  it("forget what the server has when the session is closed", async () => {
    const { openSession, closeSession, closeAllSessions, sessionOf, capabilitiesOf } = await load();
    acceptNext("a");
    await openSession("a");
    closeSession("a");
    expect(sessionOf("a")).toBeNull();
    expect(capabilitiesOf("a")).toBeNull();
    for (const serverId of ["a", "b"]) {
      acceptNext(serverId);
      await openSession(serverId);
    }
    expect([sessionOf("a")?.state, sessionOf("b")?.state]).toEqual(["connected", "connected"]);
    closeAllSessions();
    expect([sessionOf("a"), sessionOf("b")]).toEqual([null, null]);
  });

  it("do not come back when the answer arrives after closing", async () => {
    const { openSession, closeSession, sessionOf, OperationCancelledError } = await load();
    const held = heldConnection();
    const attempt = openSession("a");
    closeSession("a");
    expect(sessionOf("a")).toBeNull();
    held.answer("a");
    await expect(attempt).rejects.toBeInstanceOf(OperationCancelledError);
    expect(sessionOf("a")).toBeNull();
    // То же для сбоя, пришедшего после закрытия: причины у закрытого сеанса нет.
    const late = heldConnection();
    const second = openSession("a");
    closeSession("a");
    late.fail({ kind: "message", message: "No route to host" });
    await expect(second).rejects.toBeDefined();
    expect(sessionOf("a")).toBeNull();
  });

  it("stop connecting as soon as the user cancels, and connect anew when asked again", async () => {
    const { openSession, sessionOf, OperationCancelledError } = await load();
    const { cancelOperation, operations } = await import("./operations");
    const stuck = heldConnection();
    const attempt = openSession("a");
    cancelOperation(operations.value.active[0]?.id ?? "");
    // Сервер так и не ответил, а карточка уже снова предлагает подключиться.
    await expect(attempt).rejects.toBeInstanceOf(OperationCancelledError);
    expect(sessionOf("a")).toBeNull();
    const again = heldConnection();
    const second = openSession("a");
    expect(connects()).toBe(2);
    stuck.fail({ kind: "cancelled", message: "Operation cancelled" });
    again.answer("a");
    await second;
    expect(sessionOf("a")).toMatchObject({ state: "connected" });
  });

  it("end when a later command cannot connect without the user", async () => {
    const { openSession, endSessionAfter, sessionOf, OperationCancelledError } = await load();
    const { QuestionRefusedError } = await import("../lib/question-gate");
    const failure = (step: string) => ({ kind: "connectionFailed", step, server: "a", host: "10.0.0.1", port: 22, detail: "denied", target: null, message: "rejected" });
    // Сеть пропала, чтение отменили: сеанс остаётся, следующая попытка может удаться.
    acceptNext("a");
    await openSession("a");
    for (const error of [failure("timeout"), failure("handshake"), { kind: "message", message: "boom" }, new OperationCancelledError()]) {
      expect(endSessionAfter("a", error)).toBe(false);
      expect(sessionOf("a")).toMatchObject({ state: "connected" });
    }
    // Вход отклонён: причина остаётся у сеанса.
    for (const step of ["authentication", "privateKey"]) {
      expect(endSessionAfter("a", failure(step))).toBe(true);
      expect(sessionOf("a")).toEqual({ state: "failed", failure: failure(step) });
      acceptNext("a");
      await openSession("a");
    }
    // Пользователь отказался отвечать на вопрос: сеанс закрыт без причины.
    expect(endSessionAfter("a", new QuestionRefusedError())).toBe(true);
    expect(sessionOf("a")).toBeNull();
  });

  it("have no reason when the user refused the question", async () => {
    const { openSession, sessionOf, OperationCancelledError } = await load();
    const { setPrompts } = await import("./operations");
    setPrompts({ unlock: () => Promise.resolve(), trustHostKey: () => Promise.resolve(false), replaceHostKey: () => Promise.resolve(false) });
    tauri.invoke.mockRejectedValueOnce({ kind: "hostKeyUnknown", host: "10.0.0.1", port: 22, keyType: "Ed25519", fingerprint: "SHA256:X" });
    await expect(openSession("a")).rejects.toBeInstanceOf(OperationCancelledError);
    expect(sessionOf("a")).toBeNull();
  });

  it("disconnect closes the session and tells the backend", async () => {
    const { openSession, disconnectSession, sessionOf } = await load();
    acceptNext("a");
    await openSession("a");
    await disconnectSession("a");
    expect(sessionOf("a")).toBeNull();
    expect(tauri.invoke).toHaveBeenCalledWith("disconnect_server", { serverId: "a" });
  });
});
