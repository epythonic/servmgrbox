/** Проверки очереди операций: что отменяется само, что ждёт и чем заканчивается. */
import { describe, expect, it } from "vitest";
import { createOperationQueue, isRemoteCommand, keptQuietResults, kindOf, OperationCancelledError, operationKinds, serverOf, type CommandArguments } from "./operation-queue";

/** Вызов команды, на который тест отвечает сам. */
interface Call {
  command: string;
  args: CommandArguments;
  wanted: () => boolean;
  answer: (value: unknown) => void;
  fail: (error: unknown) => void;
}

/** Ответ бэкенда приходит без типа: его, как и у `invoke`, называет вызывающий. */
function typedByCaller<T>(value: unknown): asserts value is T {
  void value;
}

/** Очередь с подставным бэкендом: вызовы и просьбы об отмене складываются в списки. */
function setup() {
  const calls: Call[] = [];
  const cancelled: string[] = [];
  let ids = 0;
  let clock = 0;
  const queue = createOperationQueue({
    execute: <T>(command: string, args: CommandArguments, _serverId: string | undefined, wanted: () => boolean) =>
      new Promise<T>((resolve, reject) => {
        calls.push({ command, args, wanted, answer: (value) => { typedByCaller<T>(value); resolve(value); }, fail: reject });
      }),
    requestCancel: (id) => { cancelled.push(id); },
    describe: (error) => (error instanceof Error ? error.message : String(error)),
    changed: () => undefined,
    now: () => (clock += 1),
    newId: () => `op-${(ids += 1)}`,
  });
  /** Вызовы команды, дошедшие до бэкенда. */
  const sent = (command: string) => calls.filter((call) => call.command === command);
  const states = () => queue.view().active.map((operation) => `${operation.command}:${operation.state}`);
  const outcomes = () => queue.view().results.map((result) => `${result.command ?? "note"}:${result.outcome}`);
  return { queue, calls, cancelled, sent, states, outcomes };
}

/** Исход обещания: значение, ошибка или «ещё не готово». */
async function settled(promise: Promise<unknown>): Promise<unknown> {
  const pending = Symbol("pending");
  const result = await Promise.race([promise.then((value) => ({ value }), (error: unknown) => ({ error })), Promise.resolve().then(() => Promise.resolve()).then(() => pending)]);
  return result === pending ? "pending" : result;
}

/** Ответ бэкенда «отменено». */
const backendCancelled = { kind: "cancelled", message: "Operation cancelled" };

describe("command kinds", () => {
  it("treats a command it does not know as an action", () => {
    expect(kindOf("brand_new_command")).toBe("action");
    expect(isRemoteCommand("brand_new_command")).toBe(false);
    expect(kindOf("list_services")).toBe("read");
    expect(kindOf("run_package_change")).toBe("long");
  });

  it("keeps out a command that never leaves this computer", () => {
    expect(isRemoteCommand("stop_tunnel")).toBe(false);
    expect(kindOf("start_tunnel")).toBe("read");
  });

  it("lets the caller name the operation and judge its answer", async () => {
    const { queue, calls } = setup();
    const run = queue.run<number>("run_saved_command", { serverId: "a" }, { id: "mine", judge: (code) => (code ? { outcome: "failed", message: `code ${String(code)}` } : null) });
    expect(queue.view().active[0]?.id).toBe("mine");
    calls[0]?.answer(3);
    await expect(run).resolves.toBe(3);
    expect(queue.view().results[0]).toMatchObject({ id: "mine", outcome: "failed", message: "code 3", judged: true });
  });

  it("never calls a changing command a read", () => {
    // `*_plan` только выясняет, что будет сделано: это чтение перед действием.
    const changing = Object.entries(operationKinds).filter(([command]) => /action|write|create|delete|upload|run_|signal_|save|reset|set_|pull/.test(command) && !command.endsWith("_plan"));
    expect(changing.filter(([, kind]) => kind === "read")).toEqual([]);
  });

  it("finds the server in the arguments", () => {
    expect(serverOf({ serverId: "a" })).toBe("a");
    expect(serverOf({ request: { serverId: "b" } })).toBe("b");
    expect(serverOf({ id: "tunnel" })).toBeUndefined();
  });
});

describe("reads", () => {
  it("replaces the earlier read of the same slot and leaves other reads alone", async () => {
    const { queue, cancelled, calls, states } = setup();
    const first = queue.run("list_services", { serverId: "a" }, { slot: "screen" });
    const other = queue.run("read_sockets", { serverId: "a" }, { slot: "side" });
    const free = queue.run("get_logs", { serverId: "a" });
    const second = queue.run("list_processes", { serverId: "a" }, { slot: "screen" });
    expect(cancelled).toEqual(["op-1"]);
    expect(states()).toEqual(["read_sockets:running", "get_logs:running", "list_processes:running"]);
    expect(calls[0]?.wanted()).toBe(false);

    calls[0]?.answer("late");
    await expect(first).rejects.toBeInstanceOf(OperationCancelledError);
    calls[3]?.answer("fresh");
    await expect(second).resolves.toBe("fresh");
    expect(await settled(other)).toBe("pending");
    expect(await settled(free)).toBe("pending");
  });

  it("carries the mark of a background read, which an action never gets", () => {
    const { queue } = setup();
    void queue.run("get_overview", { serverId: "a" }, { slot: "overview:a", background: true }).catch(() => undefined);
    void queue.run("list_services", { serverId: "a" }, { slot: "screen" }).catch(() => undefined);
    void queue.run("signal_process", { serverId: "a" }, { background: true }).catch(() => undefined);
    expect(queue.view().active.map((operation) => operation.background ?? false)).toEqual([true, false, false]);
  });

  it("does not touch an action, and an action does not touch a read", async () => {
    const { queue, cancelled, calls } = setup();
    const action = queue.run("signal_process", { serverId: "a" });
    const read = queue.run("list_services", { serverId: "a" }, { slot: "screen" });
    void queue.run("signal_process", { serverId: "b" });
    expect(cancelled).toEqual([]);
    calls[1]?.answer(["nginx"]);
    calls[0]?.answer("restarted");
    await expect(read).resolves.toEqual(["nginx"]);
    await expect(action).resolves.toBe("restarted");
  });

  it("leaves no result behind, whatever the answer", async () => {
    const { queue, calls, outcomes } = setup();
    const failed = queue.run("list_services", { serverId: "a" });
    calls[0]?.fail(new Error("No route to host"));
    await expect(failed).rejects.toThrow("No route to host");
    expect(outcomes()).toEqual([]);
    expect(queue.view().active).toEqual([]);
  });

  it("disappears at once when the user cancels it", async () => {
    const { queue, cancelled, calls } = setup();
    const read = queue.run("list_services", { serverId: "a" });
    queue.cancel("op-1");
    expect(queue.view().active).toEqual([]);
    expect(cancelled).toEqual(["op-1"]);
    calls[0]?.answer([]);
    await expect(read).rejects.toBeInstanceOf(OperationCancelledError);
  });

  it("answers the caller at once when it is cancelled or replaced, not when the server does", async () => {
    const { queue, calls } = setup();
    const cancelled = queue.run("connect_server", { serverId: "a" }, { slot: "session:a" });
    queue.cancel("op-1");
    await expect(cancelled).rejects.toBeInstanceOf(OperationCancelledError);
    const replaced = queue.run("list_services", { serverId: "a" }, { slot: "screen" });
    const fresh = queue.run("read_sockets", { serverId: "a" }, { slot: "screen" });
    await expect(replaced).rejects.toBeInstanceOf(OperationCancelledError);
    // Опоздавший ответ отменённого чтения ничего не меняет.
    calls[0]?.answer("late");
    calls[1]?.fail(new Error("late"));
    expect(await settled(fresh)).toBe("pending");
  });

  it("cancels the read of a slot only while it is still the same read", () => {
    const { queue, cancelled } = setup();
    void queue.run("get_overview", { serverId: "a" }, { slot: "screen" }).catch(() => undefined);
    queue.cancelSlot("screen", "op-9");
    expect(cancelled).toEqual([]);
    queue.cancelSlot("screen", "op-1");
    expect(cancelled).toEqual(["op-1"]);
  });
});

describe("actions", () => {
  it("run one at a time on a server, in the order they were started", async () => {
    const { queue, calls, sent, states } = setup();
    const stop = queue.run("signal_process", { serverId: "a", action: "stop" });
    const remove = queue.run("signal_process", { serverId: "a", action: "remove" });
    expect(states()).toEqual(["signal_process:running", "signal_process:queued"]);
    expect(sent("signal_process").length).toBe(1);

    calls[0]?.answer("stopped");
    await stop;
    expect(sent("signal_process").map((call) => call.args.action)).toEqual(["stop", "remove"]);
    calls[1]?.answer("removed");
    await expect(remove).resolves.toBe("removed");
  });

  it("do not wait for another server or for long work", () => {
    const { queue, calls } = setup();
    void queue.run("signal_process", { serverId: "a" });
    void queue.run("signal_process", { serverId: "b" });
    void queue.run("run_package_change", { serverId: "a" });
    expect(calls.map((call) => call.command)).toEqual(["signal_process", "signal_process", "run_package_change"]);
  });

  it("go on after an earlier one failed, and the failure stays in the results", async () => {
    const { queue, calls, outcomes } = setup();
    const first = queue.run("signal_process", { serverId: "a" });
    const second = queue.run("signal_process", { serverId: "a" });
    calls[0]?.fail(new Error("unit not found"));
    await expect(first).rejects.toThrow("unit not found");
    calls[1]?.answer("ok");
    await expect(second).resolves.toBe("ok");
    expect(outcomes()).toEqual(["signal_process:done", "signal_process:failed"]);
    expect(queue.recorded(await first.catch((error: unknown) => error))).toBe(true);
    expect(queue.recorded(new Error("unit not found"))).toBe(false);
    expect(queue.recordedServer(await first.catch((error: unknown) => error))).toBe("a");
    expect(queue.recordedServer(new Error("unit not found"))).toBeUndefined();
    expect(queue.view().results[1]).toMatchObject({ message: "unit not found", serverId: "a", seen: false });
  });

  it("get the operation id the backend cancels by", () => {
    const { queue, calls } = setup();
    void queue.run("signal_process", { serverId: "a" });
    expect(calls[0]?.args).toEqual({ serverId: "a", operationId: "op-1" });
  });

  it("never reach the server when cancelled in the queue", async () => {
    const { queue, cancelled, calls, outcomes, sent } = setup();
    const first = queue.run("run_package_change", { serverId: "a" });
    const waiting = queue.run("upload_path", { serverId: "a" }, { subject: "a.txt" });
    queue.cancel("op-2");
    await expect(waiting).rejects.toBeInstanceOf(OperationCancelledError);
    expect(cancelled).toEqual([]);
    calls[0]?.answer("done");
    await first;
    expect(sent("upload_path")).toEqual([]);
    expect(outcomes()).toEqual(["run_package_change:done"]);
  });

  it("are called interrupted when the backend only says it stopped the command", async () => {
    const { queue, cancelled, calls, outcomes } = setup();
    const restart = queue.run("signal_process", { serverId: "a" });
    queue.cancel("op-1");
    queue.cancel("op-1");
    expect(cancelled).toEqual(["op-1"]);
    expect(queue.view().active[0]).toMatchObject({ state: "running", cancelling: true });
    expect(calls[0]?.wanted()).toBe(false);
    calls[0]?.fail(backendCancelled);
    await expect(restart).rejects.toBeInstanceOf(OperationCancelledError);
    await expect(restart).rejects.toMatchObject({ outcome: "interrupted" });
    expect(outcomes()).toEqual(["signal_process:interrupted"]);
    expect(queue.view().results[0]?.seen).toBe(false);
  });

  it("are called cancelled when the backend knows nothing was written", async () => {
    const { queue, calls, outcomes } = setup();
    const save = queue.run("write_remote_file", { serverId: "a" });
    queue.cancel("op-1");
    calls[0]?.fail(backendCancelled);
    await expect(save).rejects.toBeInstanceOf(OperationCancelledError);
    expect(outcomes()).toEqual(["write_remote_file:cancelled"]);
    expect(queue.view().results[0]?.seen).toBe(true);
  });

  it("know that a saved command cancelled before its start did not run", async () => {
    const { queue, calls, outcomes } = setup();
    const run = queue.run("run_saved_command", { serverId: "a" });
    queue.cancel("op-1");
    calls[0]?.fail(backendCancelled);
    await expect(run).rejects.toMatchObject({ outcome: "cancelled" });
    expect(outcomes()).toEqual(["run_saved_command:cancelled"]);
  });

  it("report what the server did when the cancellation came too late", async () => {
    const { queue, calls, outcomes } = setup();
    const save = queue.run("write_remote_file", { serverId: "a" });
    queue.cancel("op-1");
    calls[0]?.answer({ status: "saved" });
    await expect(save).resolves.toEqual({ status: "saved" });
    expect(outcomes()).toEqual(["write_remote_file:done"]);
  });

  it("do not count an error the caller turns into a question as a failure", async () => {
    const { queue, calls, outcomes } = setup();
    const conflict = { kind: "uploadConflict", message: "1 remote file already exists" };
    const upload = queue.run("upload_path", { serverId: "a" }, { expects: (error) => error === conflict });
    calls[0]?.fail(conflict);
    await expect(upload).rejects.toBe(conflict);
    expect(outcomes()).toEqual([]);
  });
});

describe("the queue of a server", () => {
  it("is dropped without reaching the server, while the running operation goes on", async () => {
    const { queue, cancelled, calls, outcomes, states } = setup();
    const upgrade = queue.run("run_package_change", { serverId: "a" });
    const upload = queue.run("upload_path", { serverId: "a" });
    const elsewhere = queue.run("upload_path", { serverId: "b" });
    void queue.run("upload_path", { serverId: "b" }).catch(() => undefined);
    queue.dropQueued("a");
    await expect(upload).rejects.toBeInstanceOf(OperationCancelledError);
    expect(cancelled).toEqual([]);
    expect(states()).toEqual(["run_package_change:running", "upload_path:running", "upload_path:queued"]);
    expect(outcomes()).toEqual(["upload_path:notStarted"]);
    calls[0]?.answer("upgraded");
    await expect(upgrade).resolves.toBe("upgraded");
    expect(await settled(elsewhere)).toBe("pending");
  });
});

describe("results", () => {
  it("keep every failure and only the latest quiet outcomes", async () => {
    const { queue, calls } = setup();
    const failed = queue.run("signal_process", { serverId: "a" });
    calls[0]?.fail(new Error("boom"));
    await failed.catch(() => undefined);
    for (let index = 0; index < keptQuietResults + 5; index += 1) {
      const done = queue.run("signal_process", { serverId: "a" });
      calls.at(-1)?.answer("ok");
      await done;
    }
    const { results } = queue.view();
    expect(results.filter((result) => result.outcome === "done").length).toBe(keptQuietResults);
    expect(results.at(-1)).toMatchObject({ outcome: "failed", message: "boom" });
  });

  it("are marked seen, dismissed one by one or all at once", async () => {
    const { queue, calls } = setup();
    const failed = queue.run("signal_process", { serverId: "a" });
    calls[0]?.fail(new Error("boom"));
    await failed.catch(() => undefined);
    queue.report({ serverId: "b", message: "The key file changed on the server.", failed: true });
    expect(queue.view().results.map((result) => result.seen)).toEqual([false, false]);
    queue.markSeen();
    expect(queue.view().results.every((result) => result.seen)).toBe(true);
    queue.dismiss("op-1");
    expect(queue.view().results).toMatchObject([{ serverId: "b", message: "The key file changed on the server.", outcome: "failed" }]);
    queue.dismissAll();
    expect(queue.view().results).toEqual([]);
  });

  it("show the progress of a transfer on its own operation", () => {
    const { queue } = setup();
    void queue.run("upload_path", { serverId: "a" }, { subject: "a.txt" });
    void queue.run("upload_path", { serverId: "b" }, { subject: "b.txt" });
    queue.progress("op-2", { completedBytes: 5, totalBytes: 10, completedFiles: 0, totalFiles: 1 });
    queue.progress("op-missing", { completedBytes: 1, totalBytes: 1, completedFiles: 1, totalFiles: 1 });
    const [first, second] = queue.view().active;
    expect(first?.amount).toBeUndefined();
    expect(second).toMatchObject({ subject: "b.txt", amount: { completedBytes: 5, totalBytes: 10 } });
  });
});
