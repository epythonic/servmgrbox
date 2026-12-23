/** Проверки общих функций: поиск в любой раскладке, запись состояния, время операции. */
import { describe, expect, it, vi } from "vitest";
import { errorText } from "./error-text";
import { formatBytes } from "./format-bytes";
import { formatElapsed } from "./format-duration";
import { matchesQuery, swapLayout } from "./keyboard-layout";
import { createLatestSaver } from "./latest-saver";

describe("keyboard layout", () => {
  it("swaps the same keys between the layouts", () => {
    expect(swapLayout("cke;")).toBe("служ");
    expect(swapLayout("ашдуы")).toBe("files");
    expect(swapLayout("web-1")).toBe("цуи-1");
  });

  it("finds every word of the query in any layout", () => {
    expect(matchesQuery("Службы Services", "cke;")).toBe(true);
    expect(matchesQuery("web-1 203.0.113.10 prod", "prod WEB")).toBe(true);
    expect(matchesQuery("web-1 203.0.113.10 prod", "prod db")).toBe(false);
    expect(matchesQuery("anything", "  ")).toBe(true);
  });
});

describe("latest saver", () => {
  it("writes one value at a time and finishes with the last one", async () => {
    const releases: (() => void)[] = [];
    const written: number[] = [];
    const save = createLatestSaver<number>((value) => {
      written.push(value);
      return new Promise((resolve) => releases.push(resolve));
    }, vi.fn());
    for (const value of [1, 2, 3, 4]) save(value);
    expect(written).toEqual([1]);
    releases.shift()?.();
    await vi.waitFor(() => { expect(written).toEqual([1, 4]); });
  });

  it("reports a failure once until a write succeeds", async () => {
    let broken = true;
    const onError = vi.fn();
    const write = vi.fn(() => (broken ? Promise.reject(new Error("disk is full")) : Promise.resolve()));
    const save = createLatestSaver<number>(write, onError);
    /** Пишет значение и ждёт, пока запись закончится. */
    const settle = async (value: number, calls: number): Promise<void> => {
      save(value);
      await vi.waitFor(() => { expect(write).toHaveBeenCalledTimes(calls); });
      await Promise.resolve();
    };
    await settle(1, 1);
    await settle(2, 2);
    expect(onError).toHaveBeenCalledTimes(1);
    broken = false;
    await settle(3, 3);
    broken = true;
    await settle(4, 4);
    await vi.waitFor(() => { expect(onError).toHaveBeenCalledTimes(2); });
  });
});

describe("formatting", () => {
  it("shows how long an operation runs", () => {
    expect([0, 7.9, 750, 3909, -1].map(formatElapsed)).toEqual(["0:00", "0:07", "12:30", "1:05:09", "0:00"]);
  });

  it("takes the message out of any error", () => {
    expect(errorText({ kind: "message", message: "no route" })).toBe("no route");
    expect(errorText(new Error("boom"))).toBe("boom");
    expect(errorText("plain")).toBe("plain");
    expect(errorText(undefined)).toBe("undefined");
  });
});

describe("amount of data", () => {
  it("is shown with at most three digits", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(10 * 1024 * 1024)).toBe("10 MB");
    expect(formatBytes(123.4 * 1024 * 1024)).toBe("123 MB");
    expect(formatBytes(3 * 1024 ** 4)).toBe("3 TB");
    expect(formatBytes(5000 * 1024 ** 4)).toBe("5000 TB");
  });
});
