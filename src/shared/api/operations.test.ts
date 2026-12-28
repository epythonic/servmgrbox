/** Проверки связи очереди операций с бэкендом: аргументы, отмена, ход передачи, вопросы. */
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { TransferProgress } from "./models";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (event: string, handler: (event: { payload: unknown }) => void) => { tauri.listeners.set(event, handler); return Promise.resolve(() => undefined); },
}));

/** Модуль с чистым состоянием: очередь у него одна на всё приложение. */
async function load() {
  vi.resetModules();
  return import("./operations");
}

/** Ждёт, пока разойдутся обещания. */
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("operations", () => {
  beforeEach(() => {
    tauri.invoke.mockReset();
    tauri.listeners.clear();
  });

  it("sends the command with the id of its operation and shows it while it runs", async () => {
    const { operations, runOperation } = await load();
    let answer: (value: unknown) => void = () => undefined;
    tauri.invoke.mockImplementationOnce(() => new Promise((resolve) => { answer = resolve; }));
    const services = runOperation<string[]>("list_services", { serverId: "a" });
    const [shown] = operations.value.active;
    expect(shown).toMatchObject({ command: "list_services", serverId: "a", kind: "read", state: "running" });
    expect(tauri.invoke).toHaveBeenCalledWith("list_services", { serverId: "a", operationId: shown?.id });
    answer(["nginx"]);
    await expect(services).resolves.toEqual(["nginx"]);
    expect(operations.value.active).toEqual([]);
  });

  it("asks the backend to cancel a running action and reports what it answered", async () => {
    const { operations, runOperation, cancelOperation, workOf } = await load();
    let fail: (error: unknown) => void = () => undefined;
    tauri.invoke.mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject; }));
    tauri.invoke.mockResolvedValue(null);
    const restart = runOperation("signal_process", { serverId: "a" });
    const id = operations.value.active[0]?.id ?? "";
    expect(workOf("a").length).toBe(1);
    expect(workOf("b")).toEqual([]);
    cancelOperation(id);
    expect(tauri.invoke).toHaveBeenCalledWith("cancel_operation", { operationId: id });
    fail({ kind: "cancelled", message: "Operation cancelled" });
    await expect(restart).rejects.toThrow("Operation cancelled");
    expect(operations.value.results).toMatchObject([{ command: "signal_process", outcome: "interrupted", serverId: "a" }]);
  });

  it("tells a failure inside the app in words, and the next command runs", async () => {
    const { operations, runOperation } = await load();
    tauri.invoke.mockRejectedValueOnce({ kind: "crashed", message: "The app failed inside the command" });
    tauri.invoke.mockResolvedValueOnce("done");
    const broken = runOperation("signal_process", { serverId: "a" });
    const next = runOperation("signal_process", { serverId: "a" });
    await expect(broken).rejects.toMatchObject({ kind: "crashed", message: "The app failed inside. What was done is unknown: check the state before you repeat it." });
    await expect(next).resolves.toBe("done");
    expect(operations.value.results.map(({ outcome, message }) => [outcome, message?.includes("check the state") ?? false])).toContainEqual(["failed", true]);
  });

  it("puts the progress of a transfer on its operation", async () => {
    const { operations, runOperation, watchTransfers } = await load();
    await watchTransfers();
    tauri.invoke.mockImplementation(() => new Promise(() => undefined));
    void runOperation("upload_path", { serverId: "a" }, { subject: "a.txt" });
    void runOperation("upload_path", { serverId: "a" }, { subject: "b.txt" });
    const [running, waiting] = operations.value.active;
    const progress: TransferProgress = { transferId: running?.id ?? "", completedBytes: 3, totalBytes: 9, completedFiles: 0, totalFiles: 1 };
    tauri.listeners.get("transfer-progress")?.({ payload: progress });
    expect(operations.value.active[0]?.amount).toEqual({ completedBytes: 3, totalBytes: 9, completedFiles: 0, totalFiles: 1 });
    expect(operations.value.active[1]).toMatchObject({ id: waiting?.id, state: "queued" });
    expect(operations.value.active[1]?.amount).toBeUndefined();
  });

  it("asks about a host key through the owner of the windows and saves the key", async () => {
    const { runOperation, setPrompts } = await load();
    const trustHostKey = vi.fn(() => Promise.resolve(true));
    setPrompts({ unlock: () => Promise.resolve(), trustHostKey, replaceHostKey: () => Promise.resolve(false) });
    tauri.invoke
      .mockRejectedValueOnce({ kind: "hostKeyUnknown", host: "web", port: 2222, keyType: "Ed25519", fingerprint: "SHA256:WEB" })
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce("connected");
    await expect(runOperation("connect_server", { serverId: "a" })).resolves.toBe("connected");
    expect(trustHostKey).toHaveBeenCalledWith({ host: "web", port: 2222, keyType: "Ed25519", fingerprint: "SHA256:WEB" }, "a");
    expect(tauri.invoke.mock.calls[1]).toEqual(["accept_host_key", { serverId: "a", expectedHost: "web", expectedPort: 2222, expectedFingerprint: "SHA256:WEB" }]);
  });

  it("unlocks the vault for a local command without making it an operation", async () => {
    const { operations, runLocal, setPrompts } = await load();
    const unlock = vi.fn(() => Promise.resolve());
    setPrompts({ unlock, trustHostKey: () => Promise.resolve(false), replaceHostKey: () => Promise.resolve(false) });
    tauri.invoke.mockRejectedValueOnce({ kind: "masterPasswordRequired", message: "locked" }).mockResolvedValueOnce([]);
    await expect(runLocal("list_servers")).resolves.toEqual([]);
    expect(unlock).toHaveBeenCalledTimes(1);
    expect(operations.value.active).toEqual([]);
    expect(tauri.invoke).toHaveBeenLastCalledWith("list_servers", undefined);
  });

  it("drops the queue of a server and keeps what the screens report", async () => {
    const { operations, runOperation, dropQueuedOperations, reportOutcome, dismissResult, markResultsSeen } = await load();
    tauri.invoke.mockImplementation(() => new Promise(() => undefined));
    void runOperation("run_package_change", { serverId: "a" });
    const upload = runOperation("upload_path", { serverId: "a" });
    dropQueuedOperations("a");
    await expect(upload).rejects.toThrow("Operation cancelled");
    reportOutcome({ serverId: "b", message: "The key file changed on the server.", failed: true });
    await flush();
    expect(operations.value.results.map((result) => result.outcome)).toEqual(["failed", "notStarted"]);
    markResultsSeen();
    expect(operations.value.results.every((result) => result.seen)).toBe(true);
    dismissResult(operations.value.results[0]?.id ?? "");
    expect(operations.value.results.length).toBe(1);
  });

  it("names a refusal with a code in words, never as an object", async () => {
    const { operations, runOperation } = await load();
    const { setLanguage } = await import("../i18n");
    setLanguage("en");
    const refusals = [
      { kind: "cronFailed", reason: "field", target: "24", detail: "", field: "hour", hint: { kind: "sundayIsZero" } },
      { kind: "cronFailed", reason: "rejected", target: "", detail: "bad minute", field: null, hint: null },
      { kind: "composeFailed", reason: "notFound", target: "shop", detail: "", changes: null, project: null },
      { kind: "keyFailed", reason: "noSpace", target: "/root/.ssh/authorized_keys", detail: "disk quota" },
      { kind: "keyLoginFailed", reason: "needsMore", obstacle: null, verdict: null, connection: null, left: null, detail: "" },
    ];
    for (const refusal of refusals) {
      tauri.invoke.mockImplementationOnce(() => Promise.reject(refusal));
      await expect(runOperation("run_cron_action", { serverId: "a" })).rejects.toBeDefined();
    }
    const messages = operations.value.results.map((result) => JSON.stringify(result)).join(" ");
    expect(messages).not.toContain("[object Object]");
    for (const words of ["“hour” field is not valid: 24", "knows Sunday only as 0", "bad minute", "shop", "no space left", "disk quota", "One key is not enough"]) expect(messages).toContain(words);
  });
});
