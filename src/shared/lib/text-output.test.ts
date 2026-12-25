/** Проверки вывода программ: последовательности терминала, возврат каретки, порции и предел. */
import { describe, expect, it } from "vitest";
import { addText, liveLimit, noText, plainText, shownText, type LiveText } from "./text-output";

const esc = "\u001b";

/** Собирает текст из порций. */
function collect(chunks: readonly string[]): LiveText {
  return chunks.reduce((text, chunk) => addText(text, chunk, false), noText);
}

describe("plain text", () => {
  it("drops the sequences of a terminal and keeps the text", () => {
    expect(plainText(`${esc}[1;31mred${esc}[0m and ${esc}[2Kplain`)).toBe("red and plain");
    expect(plainText(`${esc}]0;title\u0007text ${esc}]8;;https://example.com${esc}\\link${esc}]8;;${esc}\\`)).toBe("text link");
    expect(plainText(`${esc}(Bbox${esc}=${esc}7`)).toBe("box");
    expect(plainText("a\u0000b\u0007c\td\n")).toBe("abc\td\n");
    expect(plainText("[31m is not a sequence <b>")).toBe("[31m is not a sequence <b>");
  });

  it("shows what a terminal would leave after a carriage return", () => {
    expect(plainText("10%\r20%\r100%\ndone\n")).toBe("100%\ndone\n");
    expect(plainText("long line\rshort")).toBe("shortline");
    expect(plainText("one\r\ntwo\r\n")).toBe("one\ntwo\n");
    expect(plainText("abc\b\bX")).toBe("aX");
  });
});

describe("live text", () => {
  it("does not depend on where the output was split", () => {
    const whole = `a${esc}[31mred${esc}[0m\n10%\r99%\r\nlast ${esc}]0;t\u0007line`;
    for (let cut = 0; cut <= whole.length; cut += 1) {
      expect(shownText(collect([whole.slice(0, cut), whole.slice(cut)])), String(cut)).toBe("ared\n99%\nlast line");
    }
  });

  it("never shows a half of a sequence", () => {
    for (const half of [esc, `${esc}[`, `${esc}[3`, `${esc}]0;ti`]) expect(shownText(collect([`ok${half}`])), JSON.stringify(half)).toBe("ok");
  });

  it("keeps the end of a long output, whole lines", () => {
    const chunks = Array.from({ length: 300 }, (_, index) => `line ${String(index)} ${"x".repeat(990)}\n`);
    const text = collect(chunks);
    expect(text.cut).toBe(true);
    expect(text.lines.length).toBeLessThanOrEqual(liveLimit);
    expect(text.lines.startsWith("line 2")).toBe(true);
    expect(text.lines.endsWith(chunks.at(-1) ?? "")).toBe(true);
  });

  it("does not join what stood on both sides of a gap", () => {
    const text = addText(collect(["before\nhal"]), "f after\n", true);
    expect(text).toEqual({ lines: "f after\n", rest: "", cut: true });
  });
});
