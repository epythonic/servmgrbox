/**
 * Буфер обмена системы, только текст. Идёт через приложение, а не через
 * `navigator.clipboard`: на его чтение WebKit показывает ещё одну кнопку
 * подтверждения. Вызывается только по действию пользователя.
 */
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";

/** Текст из буфера. Отклоняется, если текста там нет или система не дала его прочитать. */
export async function readClipboard(): Promise<string> {
  const text = await readText();
  if (!text) throw new Error("The clipboard holds no text");
  return text;
}

/** Кладёт текст в буфер вместо прежнего содержимого. Отклоняется, если система не дала записать. */
export function writeClipboard(text: string): Promise<void> {
  return writeText(text);
}
