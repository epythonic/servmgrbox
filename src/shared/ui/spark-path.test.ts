/** Проверки пути графика: правый край, разрывы и одинокая точка. */
import { describe, expect, it } from "vitest";
import { measuredCount, sparkPath } from "./spark-path";

const frame = { width: 100, height: 20, max: 100, slots: 5, inset: 0 };

describe("spark path", () => {
  it("puts the last value at the right edge and keeps the step", () => {
    expect(sparkPath([0, 50, 100], frame)).toBe("M50 20L75 10L100 0");
    expect(sparkPath([0, 25, 50, 75, 100], frame)).toBe("M0 20L25 15L50 10L75 5L100 0");
  });

  it("breaks the line where nothing was measured", () => {
    expect(sparkPath([0, 100, null, 100, 0], frame)).toBe("M0 20L25 0M75 0L100 20");
  });

  it("draws a value without neighbours as a dot", () => {
    expect(sparkPath([50], frame)).toBe("M100 10h0");
    expect(sparkPath([0, 0, null, 50, null], frame)).toBe("M0 20L25 20M75 10h0");
  });

  it("shows only the latest values that fit", () => {
    expect(sparkPath([100, 100, 0, 0, 0, 0, 0], frame)).toBe("M0 20L25 20L50 20L75 20L100 20");
  });

  it("keeps values inside the frame", () => {
    expect(sparkPath([-5, 250], frame)).toBe("M75 20L100 0");
    expect(sparkPath([10, 10], { ...frame, max: 0 })).toBe("M75 0L100 0");
    expect(sparkPath([], frame)).toBe("");
    expect(sparkPath([null, Number.NaN], frame)).toBe("");
  });

  it("counts what was measured", () => {
    expect(measuredCount([1, null, 2, Number.NaN])).toBe(2);
    expect(measuredCount([])).toBe(0);
  });
});
