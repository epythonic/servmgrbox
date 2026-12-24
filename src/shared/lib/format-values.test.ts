/** Проверки расчёта объёма, длительности и доли. */
import { describe, expect, it } from "vitest";
import { clampShare, leadingParts, splitBytes, splitDuration } from "./format-values";

describe("format values", () => {
  it("splits bytes into a number of up to three digits and a unit", () => {
    expect(splitBytes(0)).toEqual({ value: 0, unit: "B", digits: 0 });
    expect(splitBytes(1023)).toEqual({ value: 1023, unit: "B", digits: 0 });
    expect(splitBytes(1536)).toEqual({ value: 1.5, unit: "KB", digits: 2 });
    expect(splitBytes(12 * 1024 ** 3)).toEqual({ value: 12, unit: "GB", digits: 1 });
    expect(splitBytes(250 * 1024 ** 2)).toMatchObject({ unit: "MB", digits: 0 });
    expect(splitBytes(5000 * 1024 ** 4)).toMatchObject({ value: 5000, unit: "TB" });
    expect(splitBytes(-5)).toMatchObject({ value: 0, unit: "B" });
    // Чуть меньше гигабайта после округления — это 1 ГБ, а не 1024 МБ.
    expect(splitBytes(1024 ** 3 - 4096)).toMatchObject({ value: 1, unit: "GB" });
    expect(splitBytes(1024 ** 3 - 1024 ** 2)).toMatchObject({ value: 1023, unit: "MB" });
  });

  it("splits seconds into days, hours and minutes", () => {
    expect(splitDuration(169330)).toEqual({ days: 1, hours: 23, minutes: 2 });
    expect(splitDuration(59)).toEqual({ days: 0, hours: 0, minutes: 0 });
    expect(splitDuration(3600)).toEqual({ days: 0, hours: 1, minutes: 0 });
  });

  it("keeps the two leading parts of a duration", () => {
    expect(leadingParts({ days: 3, hours: 4, minutes: 50 })).toEqual([{ unit: "days", count: 3 }, { unit: "hours", count: 4 }]);
    expect(leadingParts({ days: 0, hours: 5, minutes: 12 })).toEqual([{ unit: "hours", count: 5 }, { unit: "minutes", count: 12 }]);
    expect(leadingParts({ days: 2, hours: 0, minutes: 30 })).toEqual([{ unit: "days", count: 2 }]);
    expect(leadingParts({ days: 0, hours: 0, minutes: 7 })).toEqual([{ unit: "minutes", count: 7 }]);
    expect(leadingParts({ days: 0, hours: 0, minutes: 0 })).toEqual([]);
  });

  it("keeps a share between nothing and all", () => {
    expect([clampShare(-1), clampShare(0.5), clampShare(7), clampShare(Number.NaN)]).toEqual([0, 0.5, 1, 0]);
  });
});
