/** Фраза нового ключа: что ввели и годится ли это. */

/** Введённое в окне. */
export interface NewKeyPhrase {
  phrase: string;
  repeated: string;
  /** Пользователь отказался от фразы сам. */
  bare: boolean;
}

/** Поле, которое надо исправить, и почему; `null` — ключ можно создавать. */
export function phraseProblem({ phrase, repeated, bare }: NewKeyPhrase): { field: "phrase" | "repeated"; reason: "empty" | "different" } | null {
  if (bare) return null;
  if (!phrase) return { field: "phrase", reason: "empty" };
  return phrase === repeated ? null : { field: "repeated", reason: "different" };
}
