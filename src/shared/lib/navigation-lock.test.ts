/** Проверки замка навигации: каждый удерживающий снимает только свой запрет. */
import { describe, expect, it } from "vitest";
import { hasUnsavedWork, holdNavigation, navigationHeld } from "./navigation-lock";

describe("navigation lock", () => {
  it("holds until every window has released it", () => {
    expect(navigationHeld.value).toBe(false);
    const first = holdNavigation();
    const second = holdNavigation();
    expect(navigationHeld.value).toBe(true);
    first();
    first();
    expect(navigationHeld.value).toBe(true);
    second();
    expect(navigationHeld.value).toBe(false);
  });

  it("asks every window about unsaved text at the moment of the question", () => {
    let dirty = false;
    const release = holdNavigation(() => dirty);
    const plain = holdNavigation();
    expect(hasUnsavedWork()).toBe(false);
    dirty = true;
    expect(hasUnsavedWork()).toBe(true);
    release();
    expect(hasUnsavedWork()).toBe(false);
    plain();
  });
});
