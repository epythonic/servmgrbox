/** Проверки правил центра проблем: когда проблема началась, когда закончилась и о чём сказано «не проверено». */
import { describe, expect, it } from "vitest";
import type { ContainerSignals, FileSystem, SystemSignals, UpdateSignals } from "@/shared/api/models";
import { hasEnded, judgeContainers, judgeSystem, judgeUpdates, nothingKnown, ordered, placeOf, type PartVerdict } from "./rules";

const second = 1000;

/** Файловая система, занятая на столько процентов. */
function disk(mount: string, space: number, change: Partial<FileSystem> = {}): FileSystem {
  return { mount, otherMounts: [], source: "/dev/sda1", fileSystem: "ext4", kind: "disk", silent: false, space: { totalBytes: 100, usedBytes: space, availableBytes: 100 - space, reservedBytes: 0, percent: space }, inodes: { total: 100, used: 10, percent: 10 }, ...change };
}

/** Память, занятая на столько процентов. */
const memory = (percent: number) => ({ usedBytes: percent, freeBytes: 100 - percent, totalBytes: 100, percent });

/** Спокойный сервер с этими отличиями. */
function system(change: Partial<SystemSignals> = {}): SystemSignals {
  return { memory: memory(40), load: 0.5, cores: 4, uptimeSeconds: 60, disks: [disk("/", 40)], services: { status: "known", names: [] }, ...change };
}

/** Проводит сервер через несколько чтений и возвращает последнее состояние. */
function after(...readings: SystemSignals[]): PartVerdict {
  return readings.reduce<PartVerdict>((state, signals, index) => judgeSystem(signals, state, index * 60 * second), nothingKnown);
}

/** Ключи и уровни проблем. */
const told = ({ problems }: PartVerdict): string[] => problems.map(({ key, level }) => `${key} ${level}`);

describe("disks", () => {
  it("are a problem above the limits", () => {
    expect(told(after(system({ disks: [disk("/", 90), disk("/var", 91), disk("/srv", 96)] })))).toEqual(["disk:/var attention", "disk:/srv critical"]);
  });

  it("tell inodes from space and give one problem", () => {
    const state = after(system({ disks: [disk("/", 92, { inodes: { total: 100, used: 97, percent: 97 } })] }));
    expect(told(state)).toEqual(["disk:/ critical"]);
    expect(state.problems[0]?.fact).toMatchObject({ kind: "disk", by: "inodes", percent: 97 });
  });

  it("do not flicker around the limit", () => {
    expect(told(after(system({ disks: [disk("/", 91)] }), system({ disks: [disk("/", 89)] })))).toEqual(["disk:/ attention"]);
    expect(told(after(system({ disks: [disk("/", 96)] }), system({ disks: [disk("/", 91)] })))).toEqual(["disk:/ critical"]);
    expect(told(after(system({ disks: [disk("/", 96)] }), system({ disks: [disk("/", 89)] })))).toEqual(["disk:/ attention"]);
    expect(told(after(system({ disks: [disk("/", 93)] }), system({ disks: [disk("/", 84)] })))).toEqual([]);
  });

  it("that do not answer are not checked, and their problem stays", () => {
    const silent = disk("/mnt", 0, { silent: true, space: null, inodes: null });
    expect(after(system({ disks: [disk("/", 10), silent] })).unchecked).toEqual([{ check: "silentDisk", mount: "/mnt" }]);
    const state = after(system({ disks: [disk("/", 10), disk("/mnt", 97)] }), system({ disks: [disk("/", 10), silent] }));
    expect(told(state)).toEqual(["disk:/mnt critical"]);
    expect(state.problems[0]?.seenAt).toBe(0);
    // Отключённая файловая система уносит проблему с собой.
    expect(told(after(system({ disks: [disk("/mnt", 97)] }), system()))).toEqual([]);
  });
});

describe("memory", () => {
  it("is a problem only after three readings in a row", () => {
    const low = system({ memory: memory(96) });
    expect(told(after(low, low))).toEqual([]);
    expect(told(after(low, low, low))).toEqual(["memory critical"]);
    expect(told(after(low, system({ memory: memory(70) }), low, low))).toEqual([]);
  });

  it("is confirmed by the mildest of the readings", () => {
    const [low, lower] = [system({ memory: memory(92) }), system({ memory: memory(97) })];
    expect(told(after(lower, low, lower))).toEqual(["memory attention"]);
    expect(told(after(low, low, low, lower))).toEqual(["memory attention"]);
    expect(told(after(low, low, low, lower, lower, lower))).toEqual(["memory critical"]);
  });

  it("asks to look more often while it is not certain", () => {
    const low = system({ memory: memory(96) });
    expect([after(system()), after(low), after(low, low), after(low, low, low)].map(({ suspicious }) => suspicious)).toEqual([false, true, true, false]);
  });

  it("does not count readings from before a long pause", () => {
    const low = system({ memory: memory(96) });
    expect(told(judgeSystem(low, after(low, low), 3600 * second))).toEqual([]);
  });

  it("ends when there is enough of it again", () => {
    const low = system({ memory: memory(92) });
    expect(told(after(low, low, low, system({ memory: memory(87) })))).toEqual(["memory attention"]);
    expect(told(after(low, low, low, system({ memory: memory(80) })))).toEqual([]);
    expect(told(after(low, low, low, system({ memory: null })))).toEqual(["memory attention"]);
  });
});

describe("load and services", () => {
  it("compares the load with the cores", () => {
    expect(told(after(system({ load: 9 })))).toEqual(["load attention"]);
    expect(told(after(system({ load: 8 })))).toEqual([]);
    expect(told(after(system({ load: 9 }), system({ load: 7 })))).toEqual(["load attention"]);
    expect(told(after(system({ load: 9 }), system({ load: 6 })))).toEqual([]);
    expect(after(system({ load: 9, cores: null }))).toMatchObject({ problems: [], unchecked: [{ check: "load" }] });
  });

  it("names every failed service and forgets the repaired one", () => {
    const failed = system({ services: { status: "known", names: ["a.service", "b.service"] } });
    expect(told(after(failed))).toEqual(["service:a.service critical", "service:b.service critical"]);
    expect(told(after(failed, system({ services: { status: "known", names: ["b.service"] } })))).toEqual(["service:b.service critical"]);
  });

  it("does not take a silent systemd for a healthy one", () => {
    const state = after(system({ services: { status: "known", names: ["a.service"] } }), system({ services: { status: "unread", detail: "no bus" } }));
    expect(told(state)).toEqual(["service:a.service critical"]);
    expect(state.unchecked).toEqual([{ check: "services", detail: "no bus" }]);
  });

  it("says nothing about what the server does not have", () => {
    expect(after(system({ services: { status: "absent" } }))).toMatchObject({ problems: [], unchecked: [] });
    expect(judgeContainers({ status: "absent" }, nothingKnown, 0)).toEqual(nothingKnown);
  });
});

describe("containers", () => {
  const sick = judgeContainers({ status: "known", troubled: [{ name: "api", trouble: "restarting" }], complete: true }, nothingKnown, 0);

  it("are a problem when they are unhealthy or restart", () => {
    expect(told(sick)).toEqual(["container:api attention"]);
    expect(told(judgeContainers({ status: "known", troubled: [], complete: true }, sick, 1))).toEqual([]);
  });

  it("that could not be read keep their problems", () => {
    const unread: ContainerSignals[] = [{ status: "needsRoot" }, { status: "failed", detail: "stuck" }, { status: "known", troubled: [], complete: false }];
    for (const signals of unread) {
      const state = judgeContainers(signals, sick, 1);
      expect(told(state)).toEqual(["container:api attention"]);
      expect(state.unchecked).toHaveLength(1);
    }
  });
});

describe("fixes and the reboot", () => {
  const day = 86_400;
  /** Ответ Debian с этими отличиями. */
  const updates = (change: Partial<UpdateSignals> = {}, answer: Partial<NonNullable<UpdateSignals["updates"]>> = {}): UpdateSignals => ({
    manager: "apt", managerName: "apt", now: 100 * day, reboot: { state: "notNeeded", running: "6.1" },
    updates: { answer: "known", fixes: [], others: 0, listsUpdatedAt: 100 * day, sourceChangedAt: 99 * day, detail: "", ...answer }, ...change,
  });
  const fix = { name: "libssl3", from: "1", to: "2", held: false };

  it("are notices", () => {
    const state = judgeUpdates(updates({ reboot: { state: "needed", running: "6.1", reason: { kind: "tool" } } }, { fixes: [fix, fix] }), nothingKnown, 0);
    expect(told(state)).toEqual(["fixes notice", "reboot notice"]);
    expect(state.unchecked).toEqual([]);
  });

  it("are not called absent without grounds", () => {
    const reasons = (signals: UpdateSignals): readonly unknown[] => judgeUpdates(signals, nothingKnown, 0).unchecked;
    expect(reasons(updates({}, { answer: "noLists" }))).toMatchObject([{ check: "fixes", reason: "noLists" }]);
    expect(reasons(updates({}, { listsUpdatedAt: 80 * day }))).toMatchObject([{ check: "fixes", reason: "oldLists" }]);
    expect(reasons(updates({ manager: null, managerName: "dnf", updates: null }))).toMatchObject([{ check: "fixes", reason: "unsupported", manager: "dnf" }]);
    expect(reasons(updates({ manager: null, managerName: "", updates: null }))).toEqual([]);
    expect(reasons(updates({ reboot: { state: "unknown", running: "6.1" } }))).toMatchObject([{ check: "reboot" }]);
  });

  it("stay while the manager does not answer, but a reboot ends with its sign", () => {
    const before = judgeUpdates(updates({ reboot: { state: "needed", running: "6.1", reason: { kind: "tool" } } }, { fixes: [fix] }), nothingKnown, 0);
    expect(told(judgeUpdates(updates({ reboot: { state: "unknown", running: "6.2" } }, { answer: "unread" }), before, 1))).toEqual(["fixes notice"]);
  });
});

describe("the end of a hidden problem", () => {
  it("is known only from a check that worked", () => {
    const calm = after(system());
    for (const key of ["disk:/var", "memory", "load", "service:a.service"]) expect(hasEnded(key, calm), key).toBe(true);
    const blind = after(system({ memory: null, load: null, disks: [disk("/var", 0, { silent: true, space: null })], services: { status: "unread", detail: "" } }));
    for (const key of ["disk:/var", "memory", "load", "service:a.service"]) expect(hasEnded(key, blind), key).toBe(false);
    expect(hasEnded("disk:/", blind)).toBe(true);
    expect(hasEnded("memory", after(system({ memory: memory(96) })))).toBe(false);
    expect(hasEnded("container:api", judgeContainers({ status: "needsRoot" }, nothingKnown, 0))).toBe(false);
    expect(hasEnded("container:api", judgeContainers({ status: "absent" }, nothingKnown, 0))).toBe(true);
  });
});

describe("the list", () => {
  it("puts critical problems first and leads to their sections", () => {
    const state = after(system({ load: 20, disks: [disk("/", 92), disk("/var", 99)], services: { status: "known", names: ["a.service"] } }));
    expect(ordered(state.problems).map(({ key }) => key)).toEqual(["service:a.service", "disk:/var", "disk:/", "load"]);
    expect(ordered(state.problems).map((problem) => placeOf(problem).section)).toEqual(["services", "disk", "disk", "processes"]);
  });
});
