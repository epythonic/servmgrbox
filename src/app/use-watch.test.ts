/** Проверки того, что считается использованием приложения. */
import { describe, expect, it, vi } from "vitest";
import { reportEveryMs, watchUse } from "./use-watch";

describe("the use of the app", () => {
  it("is a key, a click or scrolling, told no more often than needed", () => {
    let time = 1_000;
    const report = vi.fn(() => Promise.resolve());
    const stop = watchUse(report, () => time);
    for (const sign of ["keydown", "pointerdown", "wheel"]) {
      document.body.dispatchEvent(new Event(sign, { bubbles: true }));
      document.body.dispatchEvent(new Event(sign, { bubbles: true }));
      time += reportEveryMs;
    }
    expect(report).toHaveBeenCalledTimes(3);
    stop();
    document.body.dispatchEvent(new Event("keydown", { bubbles: true }));
    expect(report).toHaveBeenCalledTimes(3);
  });

  it("is not a refresh of a screen or the output of a terminal", () => {
    const report = vi.fn(() => Promise.resolve());
    const stop = watchUse(report);
    for (const other of ["pointermove", "scroll", "resize", "visibilitychange", "focus", "input"]) document.body.dispatchEvent(new Event(other, { bubbles: true }));
    expect(report).not.toHaveBeenCalled();
    stop();
  });

  it("is told again after a failure or when the clock goes back", async () => {
    let time = 100_000;
    const report = vi.fn(() => Promise.resolve()).mockRejectedValueOnce(new Error("busy"));
    const stop = watchUse(report, () => time);
    window.dispatchEvent(new Event("keydown"));
    await Promise.resolve();
    await Promise.resolve();
    window.dispatchEvent(new Event("keydown"));
    expect(report).toHaveBeenCalledTimes(2);
    time = 5_000;
    window.dispatchEvent(new Event("keydown"));
    expect(report).toHaveBeenCalledTimes(3);
    stop();
  });
});
