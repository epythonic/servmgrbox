/** Проверки клавиш каркаса, прежде всего спора за Ctrl+K с терминалом. */
import { describe, expect, it } from "vitest";
import { shortcutFor } from "./shortcuts";

/** Нажатие клавиши с модификаторами. */
function press(code: string, key: string, modifiers: Partial<Record<"metaKey" | "ctrlKey" | "altKey" | "shiftKey", true>> = {}) {
  return { code, key, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...modifiers };
}

describe("shortcuts", () => {
  it("open the palette in any layout", () => {
    expect(shortcutFor(press("KeyK", "k", { ctrlKey: true }), "linux", false)).toBe("palette");
    expect(shortcutFor(press("KeyK", "л", { ctrlKey: true }), "windows", false)).toBe("palette");
    expect(shortcutFor(press("KeyK", "k", { metaKey: true }), "macos", false)).toBe("palette");
  });

  it("leave Ctrl+K to the shell in the terminal", () => {
    expect(shortcutFor(press("KeyK", "k", { ctrlKey: true }), "linux", true)).toBeNull();
    expect(shortcutFor(press("KeyK", "k", { ctrlKey: true }), "macos", true)).toBeNull();
    expect(shortcutFor(press("KeyK", "K", { ctrlKey: true, shiftKey: true }), "linux", true)).toBe("palette");
    expect(shortcutFor(press("KeyK", "k", { metaKey: true }), "macos", true)).toBe("palette");
  });

  it("collapse the panel with the same keys everywhere, in the terminal too", () => {
    expect(shortcutFor(press("Backquote", "`", { ctrlKey: true }), "macos", true)).toBe("dock");
    expect(shortcutFor(press("Backquote", "ё", { ctrlKey: true }), "linux", true)).toBe("dock");
    expect(shortcutFor(press("Backquote", "`", { metaKey: true }), "macos", false)).toBeNull();
  });

  it("open the help with F1, but not over a program in the terminal", () => {
    expect(shortcutFor(press("F1", "F1"), "macos", false)).toBe("help");
    expect(shortcutFor(press("F1", "F1"), "linux", true)).toBeNull();
    expect(shortcutFor(press("F1", "F1", { ctrlKey: true }), "linux", false)).toBeNull();
  });

  it("change the scale", () => {
    expect(shortcutFor(press("Equal", "=", { ctrlKey: true }), "linux", true)).toBe("scaleUp");
    expect(shortcutFor(press("Minus", "-", { metaKey: true }), "macos", false)).toBe("scaleDown");
    expect(shortcutFor(press("Digit0", "0", { ctrlKey: true }), "linux", false)).toBe("scaleReset");
  });

  it("ignore plain and Alt keys", () => {
    expect(shortcutFor(press("KeyK", "k"), "linux", false)).toBeNull();
    expect(shortcutFor(press("KeyK", "k", { ctrlKey: true, altKey: true }), "linux", false)).toBeNull();
  });
});
