/** Проверки расчётов «Места на диске»: дерево, остаток, повторное измерение части, сверка. */
import { describe, expect, it } from "vitest";
import type { DiskEntry, DiskMeasurement, FileSystem } from "@/shared/api/models";
import { fullPercent, troublesOf } from "@/shared/lib/file-systems";
import { accountOf, largestFiles, nameOf, rowsIn, treeOf, withPart, type Measured } from "./disk";

/** Папка измерения. */
function folder(path: string, bytes: number): DiskEntry {
  return { path, bytes, kind: "folder", modifiedAt: 1, lengthBytes: 4096 };
}

/** Файл измерения; длина по умолчанию равна занятому месту. */
function file(path: string, bytes: number, lengthBytes = bytes): DiskEntry {
  return { path, bytes, kind: "file", modifiedAt: 1, lengthBytes };
}

/** Измерение папки с этими записями. */
function measurement(root: string, entries: DiskEntry[], change: Partial<DiskMeasurement> = {}): DiskMeasurement {
  return { folder: root, entries, unnamed: [], walked: 10, unread: 0, cut: false, capped: false, whole: true, fileSystem: "ext4", usedBytes: null, held: [], gap: null, ...change };
}

/** Строки папки в виде «имя, вид, размер». */
function shown(result: DiskMeasurement, path: string): [string, string, number | null][] {
  return rowsIn(treeOf(result), result, path).map(({ name, kind, bytes }) => [name, kind, bytes]);
}

/** Измеренный сейчас диск. */
function measured(result: DiskMeasurement): Measured {
  return { result, at: 1, refreshed: new Map() };
}

describe("the tree", () => {
  const result = measurement("/", [folder("/", 1000), folder("/var", 700), folder("/var/lib", 600), file("/var/lib/big", 500), file("/swap", 200)]);

  it("shows a folder from large to small with the rest at the end", () => {
    expect(shown(result, "/")).toEqual([["var", "folder", 700], ["swap", "file", 200], ["", "rest", 100]]);
    expect(shown(result, "/var/lib")).toEqual([["big", "file", 500], ["", "rest", 100]]);
    expect(rowsIn(treeOf(result), result, "/")[0]?.share).toBe(0.7);
  });

  it("has no rest when everything is listed", () => {
    expect(shown(measurement("/srv", [folder("/srv", 5), file("/srv/a", 5)]), "/srv")).toEqual([["a", "file", 5]]);
  });

  it("keeps the way to what was measured when the walk was cut", () => {
    const cut = measurement("/", [folder("/var/lib/app", 600), folder("/usr", 300)], { cut: true });
    expect(shown(cut, "/")).toEqual([["var", "folder", null], ["usr", "folder", 300]]);
    expect(shown(cut, "/var")).toEqual([["lib", "folder", null]]);
    expect(shown(cut, "/var/lib")).toEqual([["app", "folder", 600]]);
    expect(rowsIn(treeOf(cut), cut, "/var/lib")[0]?.share).toBeNull();
  });

  it("tells a name with a line break by its beginning and does not open it", () => {
    const odd = measurement("/srv", [folder("/srv", 90)], { unnamed: [{ folder: "/srv", beginning: "/srv/x", bytes: 80 }] });
    expect(shown(odd, "/srv")).toEqual([["x", "unnamed", 80], ["", "rest", 10]]);
    expect(rowsIn(treeOf(odd), odd, "/srv").map(({ path }) => path)).toEqual([null, null]);
  });

  it("names a sparse file by its length", () => {
    const sparse = measurement("/", [folder("/", 100), file("/disk.img", 60, 6000), file("/a", 40)]);
    expect(rowsIn(treeOf(sparse), sparse, "/").map(({ sparseLength }) => sparseLength)).toEqual([6000, null]);
  });

  it("keeps a backslash as a part of the name", () => {
    expect(nameOf("/srv/a\\b")).toBe("a\\b");
    expect(nameOf("/")).toBe("/");
  });

  it("does not open a name that is not UTF-8", () => {
    const broken = measurement("/", [folder("/", 9), folder("/old\uFFFD\uFFFD", 9)]);
    expect(rowsIn(treeOf(broken), broken, "/")).toMatchObject([{ name: "old\uFFFD\uFFFD", path: null, kind: "folder", bytes: 9 }]);
  });

  it("lists files of every depth", () => {
    expect(largestFiles(result).map(({ path }) => path)).toEqual(["/var/lib/big", "/swap"]);
  });
});

describe("a folder measured again", () => {
  const before = measured(measurement("/", [folder("/", 1000), folder("/var", 700), folder("/variant", 250), folder("/var/lib", 600), file("/var/lib/big", 500)], { usedBytes: 1100 }));

  it("changes itself and the sizes of the folders above it", () => {
    const after = withPart(before, "/var/lib", measurement("/var/lib", [folder("/var/lib", 150), file("/var/lib/small", 100)], { usedBytes: 650 }), 9);
    expect(shown(after.result, "/")).toEqual([["var", "folder", 250], ["variant", "folder", 250], ["", "rest", 50]]);
    expect(shown(after.result, "/var/lib")).toEqual([["small", "file", 100], ["", "rest", 50]]);
    expect(after.result.usedBytes).toBe(650);
    expect(after.at).toBe(1);
    expect([...after.refreshed]).toEqual([["/var/lib", 9]]);
    // Папка выше измерена заново: время её части больше не нужно.
    expect([...withPart(after, "/var", measurement("/var", [folder("/var", 5)]), 12).refreshed]).toEqual([["/var", 12]]);
  });

  it("stays in the tree when little is left in it", () => {
    const after = withPart(before, "/var/lib", measurement("/var/lib", [folder("/var/lib", 1)]), 9);
    expect(shown(after.result, "/var")).toEqual([["lib", "folder", 1], ["", "rest", 100]]);
    expect(shown(after.result, "/var/lib")).toEqual([["", "rest", 1]]);
  });

  it("disappears when the server has it no more", () => {
    const after = withPart(before, "/var/lib", null, 9);
    expect(shown(after.result, "/var")).toEqual([["", "rest", 100]]);
    expect(after.result.entries.find(({ path }) => path === "/")?.bytes).toBe(400);
    expect(after.refreshed.size).toBe(0);
  });

  it("does not change the sizes above when it was cut", () => {
    const after = withPart(before, "/var/lib", measurement("/var/lib", [folder("/var/lib/a", 90)], { cut: true }), 9);
    expect(shown(after.result, "/var")).toEqual([["lib", "folder", null]]);
    expect(after.result.cut).toBe(true);
  });
});

describe("the account of a disk", () => {
  const entries = [folder("/", 25_000)];

  it("names what is not explained and why", () => {
    const held = [{ path: "/a", bytes: 5_000, mounts: ["/mnt/main", "/"], processes: [], holders: 1 }, { path: "/b", bytes: 900, mounts: ["/data"], processes: [], holders: 1 }];
    expect(accountOf(measurement("/", entries, { usedBytes: 40_000, held, unread: 3 }))).toEqual({ usedBytes: 40_000, foundBytes: 25_000, heldBytes: 5_000, gapBytes: 10_000, reasons: ["unread", "general"] });
    expect(accountOf(measurement("/", entries, { usedBytes: 40_000, fileSystem: "overlay" }))?.reasons).toEqual(["container", "general"]);
    expect(accountOf(measurement("/", entries, { usedBytes: 40_000, fileSystem: "btrfs" }))?.reasons).toEqual(["volumes", "general"]);
  });

  it("takes a small difference for a match and does not hide a surplus", () => {
    expect(accountOf(measurement("/", entries, { usedBytes: 25_200 }))?.gapBytes).toBe(0);
    expect(accountOf(measurement("/", entries, { usedBytes: 20_000 }))?.gapBytes).toBe(-5_000);
  });

  it("is not made of what was not measured", () => {
    expect(accountOf(measurement("/", entries, { usedBytes: 40_000, cut: true }))).toBeNull();
    expect(accountOf(measurement("/srv", [folder("/srv", 1)], { usedBytes: 40_000, whole: false }))).toBeNull();
    expect(accountOf(measurement("/", entries))).toBeNull();
  });
});

describe("what needs attention", () => {
  const system: FileSystem = { mount: "/", otherMounts: [], source: "/dev/sda1", fileSystem: "ext4", kind: "disk", space: { totalBytes: 100, usedBytes: 50, availableBytes: 50, reservedBytes: 0, percent: 50 }, inodes: { total: 100, used: 95, percent: 95 }, silent: false };

  it("is a full disk, a disk without inodes and a silent one", () => {
    expect(troublesOf(system)).toEqual(["inodes"]);
    expect(troublesOf({ ...system, inodes: null })).toEqual([]);
    expect(troublesOf({ ...system, inodes: null, space: { totalBytes: 100, usedBytes: 91, availableBytes: 9, reservedBytes: 0, percent: fullPercent + 1 } })).toEqual(["space"]);
    expect(troublesOf({ ...system, space: null, inodes: null, silent: true })).toEqual(["silent"]);
  });
});
