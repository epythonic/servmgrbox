/** Проверки обхода: сколько серверов сразу, кого пропускать, срок и остановка. Визиты и часы поддельные. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ConnectionStep, InventoryPart, InventoryRecord, VisitOutcome, VisitPlan } from "@/shared/api/models";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { inventoryParts } from "./search";
import { startSweep, sweepWidth, visitLimitMs, type SweepResult } from "./sweep";

/** Сервер плана; `through` — его промежуточные, от ближнего к нему. */
function plan(serverId: string, change: Partial<VisitPlan> & { through?: string[] } = {}): VisitPlan {
  const { through = [], ...rest } = change;
  return { serverId, way: [serverId, ...through], open: false, agent: false, rejectedBy: null, ...rest };
}

/** Прочитанный сервер; `gaps` — части, которые не прочитаны. */
function read(gaps: Partial<Record<InventoryPart, "needsRoot" | "failed">> = {}): VisitOutcome {
  const records = inventoryParts.map((part): InventoryRecord => {
    const gap = gaps[part];
    return { serverId: "", part, readAt: 1, asRoot: false, complete: true, content: null, failure: gap ? { at: 1, gap, detail: "" } : null };
  });
  return { outcome: "read", records };
}

/** Неудача подключения на сервере `serverId`. */
function failed(serverId: string, step: ConnectionStep): VisitOutcome {
  return { outcome: "failed", failure: { step, serverId, server: serverId, host: "h", port: 22, detail: "", target: null, message: "", login: null } };
}

/** Обход, визитами которого управляет тест: каждый ждёт, пока его не закончат. */
function sweepOf(plans: VisitPlan[]) {
  const open = new Map<string, { resolve: (outcome: VisitOutcome) => void; reject: (error: unknown) => void }>();
  const visited: string[] = [];
  const cancelled: string[] = [];
  const results = new Map<string, SweepResult>();
  let widest = 0;
  const sweep = startSweep(plans, {
    visit: ({ serverId }) => new Promise((resolve, reject) => {
      visited.push(serverId);
      open.set(serverId, { resolve, reject });
      widest = Math.max(widest, open.size);
    }),
    cancel: (serverId) => {
      cancelled.push(serverId);
      open.get(serverId)?.reject(new OperationCancelledError());
      open.delete(serverId);
    },
    settled: (serverId, result) => { results.set(serverId, result); },
  });
  let over = false;
  void sweep.finished.then(() => { over = true; });
  /** Заканчивает визит и даёт обходу продолжить. */
  async function end(serverId: string, outcome: VisitOutcome = read()): Promise<void> {
    const visit = open.get(serverId);
    if (!visit) throw new Error(`${serverId} is not being visited`);
    open.delete(serverId);
    visit.resolve(outcome);
    await vi.advanceTimersByTimeAsync(0);
  }
  /** Причина, по которой сервер не обновлён. */
  function missOf(serverId: string) {
    const result = results.get(serverId);
    return result?.kind === "missed" ? result.miss : undefined;
  }
  return { sweep, visited, cancelled, results, missOf, end, now: () => [...open.keys()], widest: () => widest, over: () => over };
}

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

describe("the sweep over the servers", () => {
  it("visits every server once and never more than four at a time", async () => {
    const ids = Array.from({ length: 50 }, (_, index) => `s${index}`);
    const run = sweepOf(ids.map((id) => plan(id)));
    expect(run.now()).toEqual(ids.slice(0, sweepWidth));
    while (!run.over()) await run.end(run.now()[0] ?? "");
    expect(run.visited).toEqual(ids);
    expect(run.widest()).toBe(sweepWidth);
    expect([...run.results.values()].every(({ kind }) => kind === "updated")).toBe(true);
  });

  it("ends at once when there is nobody to visit", async () => {
    const run = sweepOf([]);
    await vi.advanceTimersByTimeAsync(0);
    expect(run.over()).toBe(true);
  });

  it("tells a server read in part from one that was not read", async () => {
    const run = sweepOf([plan("part"), plan("none"), plan("broken"), plan("moved")]);
    await run.end("moved", { outcome: "read", records: [] });
    expect(run.missOf("moved")).toEqual({ code: "changed" });
    await run.end("part", read({ containers: "needsRoot" }));
    await run.end("none", read({ system: "failed", sites: "failed", containers: "failed", services: "failed", ports: "failed" }));
    await run.end("broken", { outcome: "broken", detail: "why" });
    const part = run.results.get("part");
    expect(part?.kind === "partial" && part.records.map((record) => record.part)).toEqual(["containers"]);
    expect(run.missOf("none")?.code).toBe("unread");
    expect(run.missOf("broken")).toEqual({ code: "broken", detail: "why" });
    expect(run.over()).toBe(true);
  });

  it("leaves a server that does not answer within a minute", async () => {
    const run = sweepOf([plan("silent"), plan("fine")]);
    await run.end("fine");
    await vi.advanceTimersByTimeAsync(visitLimitMs - 1);
    expect(run.over()).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(run.missOf("silent")).toEqual({ code: "tooLong" });
    expect(run.cancelled).toEqual(["silent"]);
    expect(run.over()).toBe(true);
  });

  it("stops in the middle and keeps what was read", async () => {
    const run = sweepOf(["a", "b", "c", "d", "e", "f"].map((id) => plan(id)));
    await run.end("a");
    run.sweep.stop();
    await vi.advanceTimersByTimeAsync(0);
    expect(run.cancelled).toEqual(["b", "c", "d", "e"]);
    expect(run.visited).not.toContain("f");
    expect(run.results.get("a")).toEqual({ kind: "updated" });
    for (const id of ["b", "c", "d", "e", "f"]) expect(run.missOf(id), id).toEqual({ code: "stopped" });
    expect(run.over()).toBe(true);
  });
});

describe("the sweep and the access to the servers", () => {
  it("does not visit a server that rejected the login earlier", () => {
    const run = sweepOf([plan("a", { rejectedBy: "a" }), plan("b", { through: ["gate"], rejectedBy: "gate" })]);
    expect(run.visited).toEqual([]);
    expect(run.missOf("a")).toEqual({ code: "rejectedBefore", by: "a" });
    expect(run.missOf("b")).toEqual({ code: "rejectedBefore", by: "gate" });
  });

  it("goes through one jump host one by one, and visits the jump host itself apart", async () => {
    const run = sweepOf([plan("gate"), plan("a", { through: ["gate"] }), plan("b", { through: ["gate"] }), plan("alone")]);
    expect(run.now()).toEqual(["gate", "alone"]);
    await run.end("gate");
    expect(run.now()).toEqual(["alone", "a"]);
    await run.end("a");
    expect(run.now()).toEqual(["alone", "b"]);
  });

  it("tries a jump host that fails only once", async () => {
    const behind = Array.from({ length: 20 }, (_, index) => plan(`s${index}`, { through: ["gate"] }));
    const run = sweepOf([...behind, plan("alone")]);
    await run.end("s0", failed("gate", "authentication"));
    expect(run.visited).toEqual(["s0", "alone"]);
    for (const { serverId } of behind.slice(1)) {
      const miss = run.missOf(serverId);
      expect(miss?.code === "failed" && miss.untried && miss.failure.serverId, serverId).toBe("gate");
    }
  });

  it("does not visit a jump host that has already failed somebody else", async () => {
    const run = sweepOf([plan("a", { through: ["gate"] }), plan("gate")]);
    await run.end("a", failed("gate", "refused"));
    expect(run.visited).toEqual(["a"]);
    const miss = run.missOf("gate");
    expect(miss?.code === "failed" && !miss.untried && miss.failure.step).toBe("refused");
  });

  it("does not blame the jump host for a failure behind it", async () => {
    const run = sweepOf([plan("a", { through: ["gate"] }), plan("b", { through: ["gate"] })]);
    await run.end("a", failed("a", "timeout"));
    expect(run.now()).toEqual(["b"]);
  });

  it("passes the question about the key of a jump host to everyone behind it", async () => {
    const run = sweepOf([plan("a", { through: ["gate"] }), plan("b", { through: ["gate"] })]);
    await run.end("a", { outcome: "hostKey", serverId: "gate", changed: true });
    expect(run.visited).toEqual(["a"]);
    expect(run.missOf("b")).toEqual({ code: "hostKeyChanged", by: "gate" });
  });

  it("reads a connected server without waiting for its jump host", () => {
    const run = sweepOf([plan("a", { through: ["gate"] }), plan("b", { through: ["gate"], open: true })]);
    expect(run.now()).toEqual(["a", "b"]);
  });

  it("says that the connection of an open server is lost and lets the others go on", async () => {
    const run = sweepOf([plan("a", { open: true, through: ["gate"] }), plan("b", { through: ["gate"] })]);
    await run.end("a", { outcome: "disconnected" });
    expect(run.missOf("a")).toEqual({ code: "disconnected" });
    await run.end("b");
    expect(run.results.get("b")).toEqual({ kind: "updated" });
  });
});

describe("the sweep and the agent", () => {
  it.each(["agentRefused", "agentSilent"] as const)("asks the agent one at a time and no more after %s", async (step) => {
    const run = sweepOf([plan("a", { agent: true }), plan("b", { agent: true }), plan("c", { agent: true }), plan("password")]);
    expect(run.now()).toEqual(["a", "password"]);
    await run.end("a");
    expect(run.now()).toEqual(["password", "b"]);
    await run.end("b", failed("b", step));
    expect(run.missOf("c")).toEqual({ code: "agentStopped" });
    expect(run.visited).toEqual(["a", "password", "b"]);
    await run.end("password");
    expect(run.results.get("password")).toEqual({ kind: "updated" });
  });

  it("goes on when the agent only lacks the key of one server", async () => {
    const run = sweepOf([plan("a", { agent: true }), plan("b", { agent: true })]);
    await run.end("a", failed("a", "agentKeyMissing"));
    expect(run.now()).toEqual(["b"]);
  });
});
