/** Поиск, который не зависит от раскладки: «cke;» находит «службы», а «ашду» — «file». */

const latin = "`qwertyuiop[]asdfghjkl;'zxcvbnm,.";
const cyrillic = "ёйцукенгшщзхъфывапролджэячсмитьбю";

const swapped = new Map<string, string>([
  ...[...latin].map((key, index): [string, string] => [key, cyrillic.charAt(index)]),
  ...[...cyrillic].map((key, index): [string, string] => [key, latin.charAt(index)]),
]);

/** Те же клавиши в другой раскладке. Символы вне букв остаются как есть. */
export function swapLayout(text: string): string {
  return [...text.toLowerCase()].map((key) => swapped.get(key) ?? key).join("");
}

/**
 * Находит ли запрос этот текст: каждое слово запроса должно встретиться в нём
 * как набрано или в другой раскладке. Пустой запрос находит всё.
 */
export function matchesQuery(text: string, query: string): boolean {
  const haystack = text.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((word) => haystack.includes(word) || haystack.includes(swapLayout(word)));
}
