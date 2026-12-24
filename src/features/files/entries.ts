/** Чистые правила экрана «Файлы» о записях папки: что как открывается и что показано в ячейках. */
import type { FolderEntry } from "@/shared/api/models";

/** Предел размера файла для редактора; тот же, что проверяет бэкенд. */
export const editorLimitBytes = 5 * 1024 * 1024;

/** Ведёт ли запись в папку: сама папка или ссылка на папку. */
export function opensAsFolder(entry: FolderEntry): boolean {
  return entry.kind === "directory" || entry.link?.end === "directory";
}

/** Оборвана ли ссылка: открыть её нельзя, удалить можно. */
export function isBroken(entry: FolderEntry): boolean {
  return entry.link?.end === "broken";
}

/**
 * Предлагать ли редактор: обычный файл или ссылка на файл в пределах размера
 * редактора. Текст ли это, выяснит только открытие.
 */
export function canEdit(entry: FolderEntry): boolean {
  const file = entry.kind === "file" || entry.link?.end === "file";
  return file && (entry.sizeBytes === null || entry.sizeBytes <= editorLimitBytes || entry.kind === "symlink");
}

/** Владелец и группа для ячейки: имена, а где сервер имени не знает — числа. `null` — нет данных. */
export function ownerText(entry: FolderEntry): string | null {
  const owner = entry.owner ?? entry.uid?.toString() ?? null;
  const group = entry.group ?? entry.gid?.toString() ?? null;
  if (owner === null && group === null) return null;
  return `${owner ?? "?"}:${group ?? "?"}`;
}

/** Общее значение свойства у записей; `null`, если оно у них разное или его нет. */
export function sharedValue<T>(entries: readonly FolderEntry[], pick: (entry: FolderEntry) => T | null): T | null {
  const first = entries[0] ? pick(entries[0]) : null;
  return entries.every((entry) => pick(entry) === first) ? first : null;
}
