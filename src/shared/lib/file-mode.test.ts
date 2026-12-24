/** Проверки записи прав: обе записи, особые биты и разбор набранного. */
import { describe, expect, it } from "vitest";
import { isOwnerName, modeOctal, modeSymbols, parseMode } from "./file-mode";

describe("file mode", () => {
  it("writes the mode the way ls does", () => {
    expect(modeSymbols(0o644)).toBe("rw-r--r--");
    expect(modeSymbols(0o755)).toBe("rwxr-xr-x");
    expect(modeSymbols(0)).toBe("---------");
    expect(modeSymbols(0o4755)).toBe("rwsr-xr-x");
    expect(modeSymbols(0o2644)).toBe("rw-r-Sr--");
    expect(modeSymbols(0o1777)).toBe("rwxrwxrwt");
    expect(modeSymbols(0o1776)).toBe("rwxrwxrwT");
  });

  it("writes the mode in octal with the special bits only when they are set", () => {
    expect(modeOctal(0o644)).toBe("644");
    expect(modeOctal(0)).toBe("000");
    expect(modeOctal(0o7)).toBe("007");
    expect(modeOctal(0o2775)).toBe("2775");
    expect(modeOctal(0o100644)).toBe("644");
  });

  it("reads back what it wrote and refuses what is not octal", () => {
    for (const mode of [0, 0o7, 0o600, 0o755, 0o4755, 0o7777]) expect(parseMode(modeOctal(mode))).toBe(mode);
    expect(parseMode(" 0755 ")).toBe(0o755);
    expect(parseMode("")).toBeNull();
    expect(parseMode("  ")).toBeNull();
    for (const text of ["999", "89", "abc", "10000", "-644", "+644", "6 4 4", "0o644"]) expect(parseMode(text), text).toBeUndefined();
  });

  it("accepts an owner that is a plain name or number", () => {
    for (const text of ["", "root", "0", "www-data", "_apt", "a.b", "machine$"]) expect(isOwnerName(text), text).toBe(true);
    for (const text of [" ", "a b", "a:b", "-R", "a;b", "$", "a$b", "$(id)", "имя", "a".repeat(65)]) expect(isOwnerName(text), text).toBe(false);
  });
});
