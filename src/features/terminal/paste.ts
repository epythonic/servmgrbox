/**
 * Вставка в терминал. Программа, которая отличает вставку от набора, получает
 * текст как есть. Остальным он приходит как набранный, и каждая строка
 * выполнилась бы сразу, поэтому сначала вопрос с самим текстом.
 */
import { i18n } from "@/shared/i18n";
import type { ConfirmRequest } from "@/shared/ui/confirm";

/** Сколько строк показать в вопросе. */
const shownLines = 8;
/** Сколько знаков строки показать. */
const shownLength = 160;

/** Вопрос перед вставкой; `null`, если вставлять можно сразу. */
export function pasteQuestion(text: string, bracketed: boolean): ConfirmRequest | null {
  if (bracketed || !/[\r\n]/u.test(text)) return null;
  const { t } = i18n.global;
  const lines = text.replace(/[\r\n]+$/u, "").split(/\r\n|\r|\n/u);
  const shown = lines.slice(0, shownLines).map((line) => (line.length > shownLength ? `${line.slice(0, shownLength)}…` : line));
  const hidden = lines.length - shown.length;
  return {
    title: t("terminal.paste.title"),
    text: [t("terminal.paste.text"), ...shown, ...(hidden > 0 ? [t("terminal.paste.more", { count: hidden }, hidden)] : [])],
    confirmLabel: t("terminal.paste.confirm"),
    cancelLabel: t("terminal.paste.cancel"),
  };
}
