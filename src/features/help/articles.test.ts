/** Проверки статей: вставки ведут на то, что есть, а переводы говорят одно и то же одинаковыми частями. */
import { describe, expect, it } from "vitest";
import { dictionaries } from "@/shared/i18n";
import { isSectionId, navigation } from "@/shared/sections";
import { articles as en } from "./articles/en";
import { articles as ru } from "./articles/ru";
import { blocksOf, isGeneralId, linesOf, partIds, piecesOf, type ArticleId, type Block } from "./article";
import { contents } from "./search";

const ids = contents.flatMap((group) => [...group.articles]);
const languages = { ru, en } as const;

/** Надпись словаря по ключу; `null`, если такой надписи нет. */
function labelOf(language: "ru" | "en", key: string): string | null {
  const found = key.split(".").reduce<unknown>((value, name) => (typeof value === "object" && value !== null ? Reflect.get(value, name) : undefined), dictionaries[language]);
  return typeof found === "string" ? found : null;
}

/** Что не так со строкой статьи. */
function faultsOf(line: string, language: "ru" | "en"): string[] {
  return piecesOf(line).flatMap((piece) => {
    if (piece.kind === "plain") return /[{}`<>]/.test(piece.text) ? [`unknown insertion: ${piece.text}`] : [];
    if (piece.kind !== "label") return [];
    const label = labelOf(language, piece.key);
    if (label === null) return [`no label ${piece.key}`];
    // Подстановки и формы числа в статье заполнить нечем.
    return /[{|]/.test(label) ? [`the label ${piece.key} has parameters`] : [];
  });
}

/** Части статьи: у общей одна. */
function partsOf(language: "ru" | "en", id: ArticleId): (readonly Block[])[] {
  const articles = languages[language];
  if (isGeneralId(id)) return [articles[id]];
  const article = articles[id];
  return partIds.map((part) => article[part]);
}

/** Вид и величина каждого куска. */
const shapeOf = (blocks: readonly Block[]): string[] => blocks.map((block) => `${block.kind} ${linesOf(block).length}`);

/** Вставки статьи: они одинаковы в обоих переводах. */
function insertionsOf(language: "ru" | "en", id: ArticleId): string[] {
  return blocksOf(languages[language], id).flatMap(linesOf).flatMap(piecesOf)
    .flatMap((piece) => {
      if (piece.kind === "plain") return [];
      if (piece.kind === "code") return [`code ${piece.text}`];
      return [piece.kind === "article" ? `article ${piece.id}` : `label ${piece.key}`];
    }).sort();
}

describe("the contents", () => {
  it("name every article once, the sections in the order of the menu", () => {
    expect(new Set(ids).size).toBe(ids.length);
    expect(ids.filter(isSectionId)).toEqual(navigation.flatMap((item) => (item.kind === "group" ? [...item.children] : [item.id])));
    expect([...ids].sort()).toEqual(Object.keys(ru).sort());
  });
});

describe.each(["ru", "en"] as const)("the articles in %s", (language) => {
  it.each(ids)("%s refers only to what exists", (id) => {
    const lines = blocksOf(languages[language], id).flatMap(linesOf);
    expect(lines.flatMap((line) => faultsOf(line, language))).toEqual([]);
    expect(lines.filter((line) => line.trim() !== line || !line)).toEqual([]);
    expect(lines.some((line) => piecesOf(line).some((piece) => piece.kind === "article" && piece.id === id)), "a link to itself").toBe(false);
  });
});

describe("the translations", () => {
  it.each(ids)("%s says the same in the same parts", (id) => {
    expect(partsOf("en", id).map(shapeOf)).toEqual(partsOf("ru", id).map(shapeOf));
    expect(insertionsOf("en", id)).toEqual(insertionsOf("ru", id));
  });

  it("are translated", () => {
    const text = (id: ArticleId): string => blocksOf(en, id).flatMap(linesOf).join(" ");
    expect(ids.filter((id) => /[а-яё]/i.test(text(id)))).toEqual([]);
    expect(ids.filter((id) => !/[а-яё]/i.test(blocksOf(ru, id).flatMap(linesOf).join(" ")))).toEqual([]);
  });
});
