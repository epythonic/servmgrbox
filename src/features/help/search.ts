/**
 * Оглавление справки и поиск по ней. Чистые функции: статьи и перевод надписей
 * приходят снаружи.
 */
import type { Language } from "@/shared/api/models";
import { dictionaries } from "@/shared/i18n";
import { sectionWords } from "@/shared/i18n/section-words";
import { matchesQuery, swapLayout } from "@/shared/lib/keyboard-layout";
import { navigation, type GroupId } from "@/shared/sections";
import { blocksOf, generalIds, isGeneralId, linesOf, piecesOf, type ArticleId, type Articles } from "./article";

/** Часть оглавления: статьи о приложении, раздел сам по себе или группа разделов. */
export interface ContentsGroup {
  /** `plain` — разделы, которые стоят в меню вне групп: заголовка у них нет. */
  id: "general" | GroupId | "plain";
  articles: readonly ArticleId[];
}

/** Оглавление: сначала о приложении, затем разделы в порядке бокового меню. Соседние разделы без группы стоят вместе. */
export const contents: readonly ContentsGroup[] = navigation.reduce<ContentsGroup[]>((groups, item) => {
  if (item.kind === "group") return [...groups, { id: item.id, articles: item.children }];
  const last = groups.at(-1);
  return last?.id === "plain" ? [...groups.slice(0, -1), { id: "plain", articles: [...last.articles, item.id] }] : [...groups, { id: "plain", articles: [item.id] }];
}, [{ id: "general", articles: generalIds }]);

/** Название статьи на этом языке. */
export function titleOf(id: ArticleId, language: Language): string {
  const messages = dictionaries[language];
  return isGeneralId(id) ? messages.help.titles[id] : messages.sections[id];
}

/** Строка статьи обычным текстом. */
export function plainText(line: string, language: Language, label: (key: string) => string): string {
  return piecesOf(line).map((piece) => (piece.kind === "article" ? titleOf(piece.id, language) : piece.kind === "label" ? label(piece.key) : piece.text)).join("");
}

/** Найденная статья. */
export interface Found {
  id: ArticleId;
  /** Место в тексте, где встретилось слово; `null` — нашлась по названию. */
  excerpt: string | null;
}

/** Сколько знаков показать по обе стороны от найденного слова. */
const around = 50;

/** Кусок текста вокруг первого слова запроса, которое в нём есть. */
export function excerptOf(text: string, query: string): string {
  const lower = text.toLowerCase();
  const places = query.toLowerCase().split(/\s+/).filter(Boolean).flatMap((word) => [lower.indexOf(word), lower.indexOf(swapLayout(word))]).filter((at) => at >= 0);
  const at = places.length ? Math.min(...places) : 0;
  // Слова на краях целые: обрывок слова читается как опечатка.
  const from = at <= around ? 0 : text.indexOf(" ", at - around) + 1;
  const end = text.lastIndexOf(" ", at + around * 2);
  const to = text.length <= at + around * 2 || end <= at ? text.length : end;
  return `${from > 0 ? "…" : ""}${text.slice(from, to)}${to < text.length ? "…" : ""}`;
}

/** Слова, по которым статью находят по названию: на обоих языках, вместе с другими именами раздела. */
function titleWords(id: ArticleId): string {
  return isGeneralId(id) ? `${titleOf(id, "ru")} ${titleOf(id, "en")}` : sectionWords(id);
}

/** Ищет статьи: сначала совпавшие по названию, затем по тексту. Порядок внутри — как в оглавлении. */
export function searchArticles(articles: Articles, query: string, language: Language, label: (key: string) => string): Found[] {
  if (!query.trim()) return [];
  const all = contents.flatMap((group) => [...group.articles]);
  const byTitle = all.filter((id) => matchesQuery(titleWords(id), query));
  const byText = all.filter((id) => !byTitle.includes(id)).flatMap((id): Found[] => {
    const lines = blocksOf(articles, id).flatMap(linesOf).map((line) => plainText(line, language, label));
    if (!matchesQuery(lines.join(" "), query)) return [];
    // Строка, где есть всё сразу, понятнее куска, где встретилось только первое слово.
    return [{ id, excerpt: excerptOf(lines.find((line) => matchesQuery(line, query)) ?? lines.join(" "), query) }];
  });
  return [...byTitle.map((id): Found => ({ id, excerpt: null })), ...byText];
}
