/** Проверки путей сервера: части, родитель, соединение и имя записи. */
import { describe, expect, it } from "vitest";
import { baseName, childOf, isEntryName, parentOf, partsOf } from "./remote-path";

describe("remote path", () => {
  it("splits a path into parts that each open their own folder", () => {
    expect(partsOf("/")).toEqual([{ name: "/", path: "/" }]);
    expect(partsOf("/var/www/my site ")).toEqual([
      { name: "/", path: "/" },
      { name: "var", path: "/var" },
      { name: "www", path: "/var/www" },
      { name: "my site ", path: "/var/www/my site " },
    ]);
    expect(partsOf("/срв/данные/").at(-1)).toEqual({ name: "данные", path: "/срв/данные" });
  });

  it("finds the parent and never climbs above the root", () => {
    expect(parentOf("/var/www")).toBe("/var");
    expect(parentOf("/var")).toBe("/");
    expect(parentOf("/")).toBe("/");
    expect(parentOf("/var/data /")).toBe("/var");
  });

  it("joins a folder and a name without touching the name", () => {
    expect(childOf("/", "etc")).toBe("/etc");
    expect(childOf("/var", " a ")).toBe("/var/ a ");
    expect(childOf("/var/", "b")).toBe("/var/b");
  });

  it("names a transfer by the last part of a local or remote path", () => {
    expect(baseName("/home/me/site.tar.gz")).toBe("site.tar.gz");
    expect(baseName("C:\\Users\\me\\site")).toBe("site");
    expect(baseName("/srv/folder/")).toBe("folder");
  });

  it("accepts only a name of one entry", () => {
    for (const name of ["a", " a ", "a b", ".env", "файл", "..."]) expect(isEntryName(name), name).toBe(true);
    for (const name of ["", ".", "..", "a/b", "/a", "a/", "a\0b"]) expect(isEntryName(name), name).toBe(false);
  });
});
