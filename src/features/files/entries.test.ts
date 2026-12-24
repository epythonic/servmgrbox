/** Проверки правил о записях папки: что открывается как папка, что идёт в редактор, как показан владелец. */
import { describe, expect, it } from "vitest";
import type { FolderEntry } from "@/shared/api/models";
import { canEdit, editorLimitBytes, isBroken, opensAsFolder, ownerText, sharedValue } from "./entries";

/** Запись с этими отличиями от обычного файла. */
function entry(change: Partial<FolderEntry> = {}): FolderEntry {
  return { name: "a", path: "/a", kind: "file", sizeBytes: 10, modifiedAt: 1, mode: 0o644, uid: 0, gid: 0, owner: "root", group: "root", hidden: false, link: null, ...change };
}

describe("folder entries", () => {
  it("opens a folder and a link to a folder as a folder", () => {
    expect(opensAsFolder(entry({ kind: "directory" }))).toBe(true);
    expect(opensAsFolder(entry({ kind: "symlink", link: { target: "sub", end: "directory" } }))).toBe(true);
    expect(opensAsFolder(entry({ kind: "symlink", link: { target: "f", end: "file" } }))).toBe(false);
    expect(opensAsFolder(entry())).toBe(false);
  });

  it("offers the editor for a file within its limit and for a link to a file", () => {
    expect(canEdit(entry())).toBe(true);
    expect(canEdit(entry({ sizeBytes: editorLimitBytes }))).toBe(true);
    expect(canEdit(entry({ sizeBytes: editorLimitBytes + 1 }))).toBe(false);
    expect(canEdit(entry({ sizeBytes: null }))).toBe(true);
    // Размер ссылки — длина её текста, а не файла: предел проверит открытие.
    expect(canEdit(entry({ kind: "symlink", sizeBytes: 4, link: { target: "big", end: "file" } }))).toBe(true);
    for (const other of [entry({ kind: "directory" }), entry({ kind: "other" }), entry({ kind: "symlink", link: { target: "x", end: "broken" } }), entry({ kind: "symlink", link: { target: "d", end: "directory" } })]) {
      expect(canEdit(other), other.kind).toBe(false);
    }
  });

  it("knows a broken link", () => {
    expect(isBroken(entry({ kind: "symlink", link: { target: "x", end: "broken" } }))).toBe(true);
    expect(isBroken(entry())).toBe(false);
  });

  it("shows the owner by name and falls back to numbers", () => {
    expect(ownerText(entry({ owner: "www-data", group: "www-data" }))).toBe("www-data:www-data");
    expect(ownerText(entry({ owner: null, uid: 1005, group: "staff" }))).toBe("1005:staff");
    expect(ownerText(entry({ owner: null, uid: null, group: null, gid: 7 }))).toBe("?:7");
    expect(ownerText(entry({ owner: null, uid: null, group: null, gid: null }))).toBeNull();
  });

  it("finds a value the entries share", () => {
    const mode = (item: FolderEntry): number | null => item.mode;
    expect(sharedValue([entry(), entry()], mode)).toBe(0o644);
    expect(sharedValue([entry(), entry({ mode: 0o600 })], mode)).toBeNull();
    expect(sharedValue([entry({ mode: null })], mode)).toBeNull();
    expect(sharedValue([], mode)).toBeNull();
  });
});
