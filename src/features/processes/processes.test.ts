/** Проверки нагрузки между чтениями, поиска, порядка и запретов. */
import { describe, expect, it } from "vitest";
import type { ProcessInfo, ProcessList } from "@/shared/api/models";
import { ageOf, keyOf, rowsOf, untouchable, userOf, visibleRows, type ProcessRow } from "./processes";

/** Процесс списка. */
function process(pid: number, change: Partial<ProcessInfo> = {}): ProcessInfo {
  return {
    pid, startedTicks: pid * 100, parent: 1, name: `p${String(pid)}`, command: null, userId: 0, user: "root", state: "sleeping", kernel: false,
    threads: 1, cpuTicks: 0, earlierCpuTicks: null, memoryBytes: 1024, guardsAccess: false, ...change,
  };
}

/** Ответ сервера с этими процессами. */
function answer(uptimeSeconds: number, processes: ProcessInfo[], change: Partial<ProcessList> = {}): ProcessList {
  return { processes, uptimeSeconds, earlierUptimeSeconds: null, ticksPerSecond: 100, cores: 4, memoryTotalBytes: null, ownOnly: false, ...change };
}

/** Нагрузка процессов по номерам. */
const loads = (rows: readonly ProcessRow[]): Record<number, number | null> => Object.fromEntries(rows.map(({ pid, cpu }) => [pid, cpu]));

describe("the load", () => {
  it("is the one between two readings, not of the whole life", () => {
    // Процесс проспал тысячу секунд и пять последних занимал ядро целиком.
    const before = answer(1000, [process(5, { cpuTicks: 10 })]);
    expect(loads(rowsOf(answer(1005, [process(5, { cpuTicks: 510 })]), before))).toEqual({ 5: 100 });
  });

  it("comes from the server itself when it read the counters twice", () => {
    const stale = answer(1, [process(5, { cpuTicks: 0 })]);
    const twice = answer(1000, [process(5, { cpuTicks: 100, earlierCpuTicks: 50 }), process(6, { cpuTicks: 9 })], { earlierUptimeSeconds: 999.5 });
    expect(loads(rowsOf(twice, stale))).toEqual({ 5: 100, 6: null });
  });

  it("is unknown when there is nothing to compare with", () => {
    const now = answer(1005, [process(5, { cpuTicks: 510 })]);
    expect(loads(rowsOf(now, null))).toEqual({ 5: null });
    // Номер занял другой процесс.
    expect(loads(rowsOf(now, answer(1000, [process(5, { startedTicks: 1, cpuTicks: 10 })])))).toEqual({ 5: null });
    // Сервер перезагрузился: его часы идут с начала.
    expect(loads(rowsOf(answer(20, [process(5, { cpuTicks: 510 })]), answer(1000, [process(5, { cpuTicks: 10 })])))).toEqual({ 5: null });
  });
});

describe("the list", () => {
  const rows = rowsOf(answer(100, [
    process(10, { name: "nginx", command: "nginx: worker", user: "www-data", cpuTicks: 100, earlierCpuTicks: 90, memoryBytes: 10 }),
    process(20, { name: "Postgres", command: "postgres -D /srv/db", user: null, userId: 999, cpuTicks: 5, earlierCpuTicks: 0, memoryBytes: 30 }),
    process(30, { name: "kworker", kernel: true, memoryBytes: null }),
    process(40, { name: "bash", memoryBytes: null }),
  ], { earlierUptimeSeconds: 99 }), null);
  /** Номера показанных процессов. */
  const pids = (query: string, kernel = false, sorting: Parameters<typeof visibleRows>[3] = "cpu"): number[] => visibleRows(rows, query, kernel, sorting).map(({ pid }) => pid);

  it("is ordered from the largest, and the unknown stands last", () => {
    expect(pids("")).toEqual([10, 20, 40]);
    expect(pids("", true, "memory")).toEqual([20, 10, 30, 40]);
    expect(pids("", false, "started")).toEqual([40, 20, 10]);
    expect(pids("", false, "name")).toEqual([40, 10, 20]);
  });

  it("is searched by name, command, user and number", () => {
    expect(pids("NGINX")).toEqual([10]);
    expect(pids("/srv/db")).toEqual([20]);
    expect(pids("999")).toEqual([20]);
    expect(pids("www")).toEqual([10]);
    expect(pids(" 4 ")).toEqual([40]);
    expect(pids("kworker")).toEqual([]);
    expect(pids("kworker", true)).toEqual([30]);
  });
});

describe("a process", () => {
  it("is known by its number and its start", () => {
    expect(keyOf(process(5))).not.toBe(keyOf(process(5, { startedTicks: 1 })));
  });

  it("has an age and a user", () => {
    expect(ageOf(process(5), answer(65, []))).toBe(60);
    expect(ageOf(process(5), answer(1, []))).toBe(0);
    expect(userOf(process(5, { user: null, userId: 1000 }))).toBe("1000");
  });

  it("may be out of reach of a signal", () => {
    expect(untouchable(process(1))).toBe("init");
    expect(untouchable(process(2, { kernel: true }))).toBe("kernel");
    expect(untouchable(process(3, { state: "zombie" }))).toBe("zombie");
    expect(untouchable(process(4))).toBeNull();
  });
});
