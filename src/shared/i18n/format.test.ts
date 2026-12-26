/** Проверки форматирования на двух языках: числительные, единицы, запись чисел. */
import { describe, expect, it } from "vitest";
import { i18n, setLanguage } from ".";
import { createFormatters } from "./format";

const format = createFormatters(
  (key, named = {}, plural) => (plural === undefined ? i18n.global.t(key, named) : i18n.global.t(key, named, plural)),
  () => i18n.global.locale.value,
);
/** Неразрывный пробел: им отделяется единица от числа. */
const nbsp = "\u00a0";

describe("formatters", () => {
  it("write a duration in Russian words with the right forms", () => {
    setLanguage("ru");
    expect(format.duration(169330)).toBe("1 день 23 часа");
    expect(format.duration(2 * 86400 + 5 * 3600)).toBe("2 дня 5 часов");
    expect(format.duration(11 * 86400 + 21 * 3600)).toBe("11 дней 21 час");
    expect(format.duration(3600 + 60)).toBe("1 час 1 минута");
    expect(format.duration(22 * 60)).toBe("22 минуты");
    expect(format.duration(5 * 60)).toBe("5 минут");
    expect(format.duration(3 * 86400)).toBe("3 дня");
    expect(format.duration(59)).toBe("меньше минуты");
  });

  it("write a duration in English words", () => {
    setLanguage("en");
    expect(format.duration(169330)).toBe("1 day 23 hours");
    expect(format.duration(3600 + 60)).toBe("1 hour 1 minute");
    expect(format.duration(59)).toBe("less than a minute");
  });

  it("write amounts and shares the way the language does", () => {
    setLanguage("ru");
    expect(format.bytes(1536)).toBe(`1,5${nbsp}КБ`);
    expect(format.bytes(12 * 1024 ** 3)).toBe(`12${nbsp}ГБ`);
    expect(format.bytes(0)).toBe(`0${nbsp}Б`);
    expect(format.percent(45.4)).toBe(`45${nbsp}%`);
    expect(format.number(0.4234, 2)).toBe("0,42");
    expect(format.fixed(2, 2)).toBe("2,00");
    setLanguage("en");
    expect(format.bytes(1536)).toBe(`1.5${nbsp}KB`);
    expect(format.percent(45.4)).toBe("45%");
    expect(format.number(0.4234, 2)).toBe("0.42");
  });

  it("follow the language after it changes", () => {
    setLanguage("ru");
    const before = format.bytes(2048);
    setLanguage("en");
    expect(format.bytes(2048)).not.toBe(before);
    expect(format.time(new Date(2026, 11, 24, 9, 5, 7).getTime())).toMatch(/09:05:07/);
  });

  it("write a day the same in any time zone", () => {
    setLanguage("ru");
    expect(format.day("2028-06-30")).toBe("30 июня 2028 г.");
    setLanguage("en");
    expect(format.day("2028-06-30")).toBe("June 30, 2028");
  });
});
