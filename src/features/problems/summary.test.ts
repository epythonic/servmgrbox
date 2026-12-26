/** Проверки сводки сервера: какой диск выбран, что неизвестно, насколько это свежо и где стоит отметка. */
import { describe, expect, it } from "vitest";
import type { FileSystem, SystemSignals } from "@/shared/api/models";
import { judgeSystem, nothingKnown } from "./rules";
import { fullestDisk, isFresh, marksOf, shortMount, summarize, systemPeriodMs } from "./summary";

/** Файловая система, занятая на столько процентов; `null` — размера сервер не сообщил. */
function disk(mount: string, percent: number | null, silent = false): FileSystem {
  return { mount, otherMounts: [], source: "/dev/sda1", fileSystem: "ext4", kind: "disk", silent, inodes: null, space: percent === null ? null : { totalBytes: 100, usedBytes: percent, availableBytes: 100 - percent, reservedBytes: 0, percent } };
}

/** Ответ сервера с этими дисками. */
function system(disks: FileSystem[], change: Partial<SystemSignals> = {}): SystemSignals {
  return { memory: { usedBytes: 40, freeBytes: 60, totalBytes: 100, percent: 40 }, load: 0.5, cores: 4, uptimeSeconds: 60, disks, services: { status: "known", names: [] }, ...change };
}

describe("the summary of a server", () => {
  it("names the fullest disk", () => {
    expect(fullestDisk([disk("/", 41), disk("/var", 78), disk("/srv", 12)])).toEqual({ mount: "/var", percent: 78 });
    expect(fullestDisk([disk("/srv", 41), disk("/", 41)])).toEqual({ mount: "/", percent: 41 });
  });

  it("does not take a silent or unmeasured disk for the fullest", () => {
    expect(fullestDisk([disk("/mnt/nas", 99, true), disk("/odd", null), disk("/", 60)])).toEqual({ mount: "/", percent: 60 });
    expect(fullestDisk([disk("/mnt/nas", null, true)])).toBeNull();
    expect(fullestDisk([])).toBeNull();
  });

  it("keeps the unknown unknown", () => {
    const signals = system([], { memory: null, load: null, cores: null });
    expect(summarize({ signals, at: 7 }, [])).toEqual({ readAt: 7, memoryPercent: null, disk: null, load: null, cores: null, problems: 0, level: null });
  });

  it("counts the problems and marks the values they are about", () => {
    const signals = system([disk("/var", 96), disk("/", 92)], { load: 9 });
    const { problems } = judgeSystem(signals, nothingKnown, 1);
    const summary = summarize({ signals, at: 1 }, problems);
    expect(summary).toMatchObject({ problems: 3, level: "critical", disk: { mount: "/var", percent: 96 }, load: 9, cores: 4 });
    expect(marksOf(problems, summary.disk)).toEqual({ memory: null, disk: "critical", load: "attention" });
    expect(marksOf(problems, { mount: "/home", percent: 5 }).disk).toBeNull();
  });

  it("is of now only right after a reading that succeeded", () => {
    expect(isFresh(0, false, systemPeriodMs)).toBe(true);
    expect(isFresh(0, true, 1)).toBe(false);
    expect(isFresh(0, false, 20 * systemPeriodMs)).toBe(false);
  });

  it("shortens a long path in the middle", () => {
    expect(shortMount("/var/lib/docker")).toBe("/var/lib/docker");
    const short = shortMount("/srv/очень/длинный/путь/к/данным/postgresql");
    expect([...short]).toHaveLength(28);
    expect(short).toMatch(/^\/srv.*….*postgresql$/);
  });
});
