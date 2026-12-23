/** Проверки словарей: подстановки, формы числа, язык системы и ключи, на которые ссылается код. */
import { describe, expect, it } from "vitest";
import { dictionaries, i18n, russianPlural, setLanguage, systemLanguage } from ".";

/** Все тексты словаря: путь ключа и строка. */
function flatten(value: object, prefix = ""): [string, string][] {
  return Object.entries(value).flatMap(([key, item]: [string, unknown]) => {
    const path = prefix ? `${prefix}.${key}` : key;
    if (typeof item === "string") return [[path, item] satisfies [string, string]];
    return typeof item === "object" && item !== null ? flatten(item, path) : [];
  });
}

/** Подстановки в фигурных скобках без повторов. */
function parameters(text: string): string[] {
  return [...new Set(text.match(/\{\w+\}/g))].sort();
}

const russian = flatten(dictionaries.ru);
const english = new Map(flatten(dictionaries.en));

describe("dictionaries", () => {
  it("have the same keys and parameters", () => {
    expect([...english.keys()].sort()).toEqual(russian.map(([key]) => key).sort());
    for (const [key, text] of russian) expect(parameters(english.get(key) ?? ""), key).toEqual(parameters(text));
  });

  it("have no empty or untranslated texts", () => {
    for (const [key, text] of [...russian, ...english]) expect(text.trim(), key).not.toBe("");
    const cyrillic = [...english].filter(([, text]) => /[а-яё]/i.test(text));
    expect(cyrillic).toEqual([]);
  });

  it("contain every key that the code asks for", () => {
    const sources = import.meta.glob<string>(["/src/**/*.vue", "/src/{app,features,shared}/**/*.ts", "!**/*.test.ts"], { query: "?raw", import: "default", eager: true });
    const known = new Set(russian.map(([key]) => key));
    const asked = Object.values(sources).flatMap((source) => [...source.matchAll(/\bt\(\s*["']([\w.-]+)["']/g)].map((match) => match[1] ?? ""));
    expect(asked.length).toBeGreaterThan(40);
    expect(asked.filter((key) => !known.has(key))).toEqual([]);
  });
});

describe("language", () => {
  it("chooses the Russian plural form", () => {
    expect([1, 21, 101, 2, 4, 22, 0, 5, 11, 12, 14, 111].map(russianPlural)).toEqual([0, 0, 0, 1, 1, 1, 2, 2, 2, 2, 2, 2]);
    setLanguage("ru");
    const count = (value: number): string => i18n.global.t("servers.count", { count: value }, value);
    expect([1, 3, 5].map(count)).toEqual(["1 сервер", "3 сервера", "5 серверов"]);
    setLanguage("en");
    expect([1, 3].map(count)).toEqual(["1 server", "3 servers"]);
    expect(document.documentElement.lang).toBe("en");
  });

  it("follows the system and falls back to English", () => {
    expect(systemLanguage(["ru-RU", "en"])).toBe("ru");
    expect(systemLanguage(["de-DE", "ru"])).toBe("en");
    expect(systemLanguage([])).toBe("en");
  });
});
