/** Проверки поиска по справке: порядок, раскладка, другой язык и кусок текста вокруг найденного. */
import { describe, expect, it } from "vitest";
import { articles } from "./articles/ru";
import { contents, excerptOf, plainText, searchArticles, titleOf } from "./search";

/** Имена найденных статей. */
const found = (query: string): string[] => searchArticles(articles, query, "ru", (key) => `[${key}]`).map(({ id }) => id);

describe("the search", () => {
  it("finds a section by its name, its other names, the other language and the wrong layout", () => {
    for (const query of ["файрвол", "ufw", "firewall", "afqhdjk"]) expect(found(query)[0], query).toBe("firewall");
  });

  it("puts a match in the title above a match in the text", () => {
    const results = searchArticles(articles, "root", "ru", (key) => key);
    const withText = results.findIndex(({ excerpt }) => excerpt !== null);
    expect(results.slice(0, withText).map(({ id }) => id)).toContain("root");
    expect(results.slice(withText).every(({ excerpt }) => excerpt !== null)).toBe(true);
  });

  it("finds a word of the text and shows it with what is around", () => {
    const result = searchArticles(articles, "nftables", "ru", (key) => key).find(({ id }) => id === "firewall");
    expect(result?.excerpt).toContain("nftables");
  });

  it("finds nothing for nonsense and for an empty query", () => {
    expect(found("щщщщщщ")).toEqual([]);
    expect(found("  ")).toEqual([]);
  });

  it("reads insertions as the names of the interface", () => {
    expect(plainText("Нажмите {=firewall.add} в {@firewall}, файл `a`", "ru", (key) => `«${key}»`)).toBe("Нажмите «firewall.add» в Файрвол, файл a");
    expect(titleOf("start", "en")).toBe("Getting started");
  });

  it("cuts the excerpt between words", () => {
    const long = `${"слово ".repeat(30)}откат ${"дальше ".repeat(30)}`.trim();
    expect(excerptOf(long, "откат")).toMatch(/^…слово .*откат дальше.*дальше…$/);
    expect(excerptOf("короткий текст про откат", "откат")).toBe("короткий текст про откат");
  });

  it("keeps the general articles first", () => {
    expect(contents[0]?.id).toBe("general");
  });
});
