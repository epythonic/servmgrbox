/**
 * Что сервер знает об исправлениях безопасности: общее для «Обновлений
 * безопасности» и списка проблем, чтобы они не отвечали по-разному.
 */
import type { SecurityState } from "../api/models";

/** Поля состояния, по которым судят об исправлениях. */
type Fixes = Pick<SecurityState, "manager" | "managerName" | "updates" | "now">;

const daySeconds = 86_400;
/** Списки старше этого о новых исправлениях не знают. */
const listsLimitDays = 7;
/** Живой источник исправлений меняется раз в день-два. */
const sourceLimitDays = 30;

/** Главный ответ об исправлениях. */
export type Verdict = "waiting" | "none" | "untold" | "noLists" | "noSource" | "unread" | "unsupported" | "noManager";

/** Что сказать об исправлениях: «нет» — только если на это есть основания. */
export function verdictOf({ manager, managerName, updates }: Fixes): Verdict {
  if (!manager || !updates) return managerName ? "unsupported" : "noManager";
  if (updates.answer !== "known") return updates.answer;
  return updates.fixes.length ? "waiting" : "none";
}

/** Не загружал ли сервер списки слишком давно. По часам сервера; без них неизвестно. */
export function areListsOld({ updates, now }: Fixes): boolean {
  return now !== null && updates?.listsUpdatedAt != null && now - updates.listsUpdatedAt > listsLimitDays * daySeconds;
}

/**
 * Перестал ли источник исправлений меняться. Сравнивается с днём загрузки списков,
 * а не с сегодняшним: что было с источником после неё, сервер не знает.
 */
export function isSourceSilent({ updates }: Fixes): boolean {
  return updates?.listsUpdatedAt != null && updates.sourceChangedAt !== null && updates.listsUpdatedAt - updates.sourceChangedAt > sourceLimitDays * daySeconds;
}
