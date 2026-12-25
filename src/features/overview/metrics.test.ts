/** Проверки расчётов обзора: процессор между чтениями, история с разрывами, диски, нагрузка. */
import { describe, expect, it } from "vitest";
import type { CpuOverview, FileSystem } from "@/shared/api/models";
import { appendGap, appendSample, chartSlots, cpuPercent, historyLimit, loadShare, pickDisks, refreshPeriodMs, sampleOf, seriesOf, type Sample } from "./metrics";

/** Процессор со счётчиками и коротким замером. */
function cpu(busy: number, total: number, percent: number | null = 7): CpuOverview {
  return { ticks: { busy, total }, percent, cores: 4, model: "Test CPU" };
}

/** Файловая система, занятая на столько процентов. */
function disk(mount: string, percent: number): FileSystem {
  const space = { usedBytes: percent, availableBytes: 100 - percent, totalBytes: 100, reservedBytes: 0, percent };
  return { mount, otherMounts: [], source: `/dev/${mount}`, fileSystem: "ext4", kind: "disk", space, inodes: null, silent: false };
}

/** Точка истории с одним значением для всех величин. */
function sample(at: number, value: number | null): Sample {
  return { at, cpu: value, memory: value, load: value };
}

describe("processor load", () => {
  it("is the share of busy time between two readings", () => {
    expect(cpuPercent(cpu(260, 1100), { ticks: { busy: 200, total: 1000 }, at: 0 }, refreshPeriodMs)).toBe(60);
    expect(cpuPercent(cpu(200, 1100), { ticks: { busy: 200, total: 1000 }, at: 0 }, refreshPeriodMs)).toBe(0);
  });

  it("falls back to the short sample of the answer", () => {
    // Первое чтение.
    expect(cpuPercent(cpu(260, 1100), null, 0)).toBe(7);
    // Счётчики пошли назад: сервер перезагрузился.
    expect(cpuPercent(cpu(5, 20), { ticks: { busy: 200, total: 1000 }, at: 0 }, refreshPeriodMs)).toBe(7);
    // Счётчики не сдвинулись.
    expect(cpuPercent(cpu(200, 1000), { ticks: { busy: 200, total: 1000 }, at: 0 }, refreshPeriodMs)).toBe(7);
    // Прошлое чтение было давно: средняя за всё это время загрузкой «сейчас» не является.
    expect(cpuPercent(cpu(260, 1100), { ticks: { busy: 200, total: 1000 }, at: 0 }, 60000)).toBe(7);
    // Прошлый ответ был без счётчиков.
    expect(cpuPercent(cpu(260, 1100), { ticks: null, at: 0 }, refreshPeriodMs)).toBe(7);
  });

  it("stays unknown when the server reported nothing", () => {
    expect(cpuPercent({ ticks: null, percent: null, cores: null, model: null }, null, 0)).toBeNull();
    expect(cpuPercent(cpu(260, 1100, null), null, 0)).toBeNull();
  });
});

describe("history", () => {
  it("takes a point from an answer and leaves unknown values unknown", () => {
    const overview = { serverId: "a", collectedAt: "", hostname: null, os: null, kernel: null, architecture: null, cpu: cpu(260, 1100), memory: null, swap: null, disks: [], uptimeSeconds: null, loadAverages: null, interfaces: [] };
    expect(sampleOf(overview, null, 5)).toEqual({ at: 5, cpu: 7, memory: null, load: null });
    const full = { ...overview, memory: { usedBytes: 1, freeBytes: 1, totalBytes: 2, percent: 50 }, loadAverages: [0.5, 0.4, 0.3] satisfies [number, number, number] };
    expect(sampleOf(full, { ticks: { busy: 200, total: 1000 }, at: 0 }, 5000)).toEqual({ at: 5000, cpu: 60, memory: 50, load: 0.5 });
  });

  it("keeps the latest points only", () => {
    let history: Sample[] = [];
    for (let index = 0; index < historyLimit + 30; index += 1) history = appendSample(history, sample(index, index));
    expect(history.length).toBe(historyLimit);
    expect(history[0]?.at).toBe(30);
    expect(history.at(-1)?.at).toBe(historyLimit + 29);
  });

  it("breaks the series at a failed reading, once however many failed", () => {
    let history = appendSample([], sample(0, 10));
    history = appendGap(history, 5000);
    history = appendGap(history, 10000);
    history = appendGap(history, 15000);
    history = appendSample(history, sample(16000, 30));
    expect(seriesOf(history, "cpu")).toEqual([10, null, 30]);
    // До первого удачного чтения отмечать нечего.
    expect(appendGap([], 5000)).toEqual([]);
  });

  it("breaks the series where the user was away", () => {
    const history = [sample(0, 10), sample(5000, 20), sample(605000, 30), sample(610000, 40)];
    expect(seriesOf(history, "memory")).toEqual([10, 20, null, 30, 40]);
    // Чтение чуть медленнее обычного разрывом не считается.
    expect(seriesOf([sample(0, 1), sample(9000, 2)], "load")).toEqual([1, 2]);
    expect(seriesOf([sample(0, 1), sample(12501, 2)], "load")).toEqual([1, null, 2]);
  });

  it("gives a short history a chart of two minutes and a long one all its points", () => {
    expect([chartSlots(0), chartSlots(3), chartSlots(24), chartSlots(60), chartSlots(500)]).toEqual([24, 24, 24, 60, historyLimit]);
  });

  it("keeps a value the server did not report as a break", () => {
    const history: Sample[] = [{ at: 0, cpu: 5, memory: null, load: 1 }, { at: 5000, cpu: 6, memory: null, load: 2 }];
    expect(seriesOf(history, "memory")).toEqual([null, null]);
    expect(seriesOf(history, "cpu")).toEqual([5, 6]);
  });
});

describe("disks", () => {
  it("show the root file system first whatever its place in the output", () => {
    const shown = pickDisks([disk("boot", 30), disk("data", 95), disk("/", 40), disk("var", 60)]);
    expect(shown.root?.mount).toBe("/");
    expect(shown.others.map((item) => item.mount)).toEqual(["data", "var", "boot"]);
    expect(shown.hidden).toBe(0);
  });

  it("show five fullest of the rest and count the others", () => {
    const many = [disk("/", 10), ...[5, 80, 20, 99, 40, 60, 70].map((percent) => disk(`m${percent}`, percent))];
    const shown = pickDisks(many);
    expect(shown.others.map((item) => item.space?.percent)).toEqual([99, 80, 70, 60, 40]);
    expect(shown.hidden).toBe(2);
  });

  it("put a silent one first and one without a size last", () => {
    const silent = { ...disk("dead", 0), space: null, silent: true };
    const closed = { ...disk("closed", 0), space: null };
    const shown = pickDisks([closed, disk("data", 95), silent, { ...silent, mount: "dead2" }]);
    expect(shown.others.map(({ mount }) => mount)).toEqual(["dead", "dead2", "data", "closed"]);
  });

  it("have no system disk when the server did not name one", () => {
    expect(pickDisks([disk("data", 50)])).toMatchObject({ root: null, hidden: 0 });
    expect(pickDisks([])).toEqual({ root: null, others: [], hidden: 0 });
  });
});

describe("load", () => {
  it("is compared with the number of cores", () => {
    expect(loadShare(2, 4)).toBe(0.5);
    expect(loadShare(6, 4)).toBe(1.5);
    expect(loadShare(2, null)).toBeNull();
    expect(loadShare(2, 0)).toBeNull();
  });
});
