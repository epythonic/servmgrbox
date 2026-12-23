/** Сообщение о том, что вкладки или настройки не сохранились. Одно на всё приложение. */
import { shallowRef } from "vue";
import { errorText } from "./error-text";

/** Причина последнего сбоя; `null`, если показывать нечего. */
export const saveFailure = shallowRef<string | null>(null);

/** Запоминает причину, чтобы каркас показал её. Повторные сбои не доходят сюда: их гасит `createLatestSaver`. */
export function reportSaveFailure(error: unknown): void {
  saveFailure.value = errorText(error);
}
