/** Проверки строк журнала: сборка из порций, предел, отметки о пропусках и поиск. */
import { describe, expect, it } from "vitest";
import { LogLines, matching, textOf, type LogRow } from "./lines";

/** Строки и отметки коротко: текст либо вид отметки с числом. */
function brief(rows: readonly LogRow[]): string[] {
  return rows.map((row) => (row.kind === "line" ? row.text : row.kind === "dropped" ? `dropped ${String(row.count)}` : row.kind));
}

describe("log lines", () => {
  it("are put together from any portions, without the sequences of a terminal", () => {
    const whole = "one\r\n\u001b[31mtwo\u001b[0m\nthree";
    for (let cut = 0; cut <= whole.length; cut += 1) {
      const lines = new LogLines();
      lines.append(whole.slice(0, cut));
      lines.append(whole.slice(cut));
      expect(brief(lines.rows()), String(cut)).toEqual(["one", "two", "three"]);
      expect(lines.received).toBe(2);
    }
  });

  it("keep the number of a line that is still being written", () => {
    const lines = new LogLines();
    lines.append("a\nhal");
    const before = lines.rows().at(-1);
    lines.append("f\nb\n");
    expect(brief(lines.rows())).toEqual(["a", "half", "b"]);
    expect(lines.rows()[1]?.id).toBe(before?.id);
    expect(lines.rows().map(({ id }) => id)).toEqual([0, 1, 2]);
  });

  it("drop the beginning over the limit and say how much", () => {
    const lines = new LogLines(10);
    lines.append("1111\n2222\n");
    expect(brief(lines.rows())).toEqual(["1111", "2222"]);
    lines.append("3333\n4444\n");
    expect(brief(lines.rows())).toEqual(["dropped 2", "3333", "4444"]);
    // Отметка одна на всё отброшенное, а номера показанных строк не меняются.
    const kept = lines.rows().at(-1)?.id;
    lines.append("5555\n");
    expect(brief(lines.rows())).toEqual(["dropped 3", "4444", "5555"]);
    expect(lines.rows()[1]?.id).toBe(kept);
    expect(lines.received).toBe(5);
  });

  it("mark what the server had to drop and where following was interrupted", () => {
    const lines = new LogLines();
    lines.resume();
    expect(lines.rows()).toEqual([]);
    lines.append("a\nb");
    lines.append("z\n", 7);
    lines.resume();
    lines.append("new\n");
    expect(brief(lines.rows())).toEqual(["a", "b", "dropped 7", "z", "resumed", "new"]);
    lines.clear();
    expect(lines.rows()).toEqual([]);
    expect(lines.received).toBe(4);
  });

  it("are found without regard to case, and copied without the marks", () => {
    const lines = new LogLines();
    lines.append("Error one\nfine\n");
    lines.append("error two\n", 3);
    expect(brief(matching(lines.rows(), " ERROR "))).toEqual(["Error one", "error two"]);
    expect(matching(lines.rows(), " ")).toHaveLength(4);
    expect(textOf(lines.rows())).toBe("Error one\nfine\nerror two");
  });
});
