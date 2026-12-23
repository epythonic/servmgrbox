/**
 * Вопрос каркаса с двумя ответами: «да, сделать» и «нет, оставить». Окно одно
 * на всё приложение; показывает его корень интерфейса, а задать вопрос может
 * любой код каркаса, в том числе хранилище, у которого своего окна нет.
 */
import { shallowRef } from "vue";

/** Что спросить. */
export interface ConfirmRequest {
  title: string;
  /** Абзацы объяснения: что произойдёт после согласия. */
  text: readonly string[];
  /** Подпись кнопки согласия: само действие, а не «ОК». */
  confirmLabel: string;
  cancelLabel: string;
}

/** Открытый вопрос и способ на него ответить. */
interface OpenConfirm extends ConfirmRequest {
  answer: (agreed: boolean) => void;
}

/** Вопрос, который сейчас на экране; `null`, если вопроса нет. */
export const openConfirm = shallowRef<OpenConfirm | null>(null);

/**
 * Задаёт вопрос и ждёт ответа. Новый вопрос отвечает на прежний отказом:
 * согласие, данное не глядя, хуже повторной просьбы.
 */
export function confirmAction(request: ConfirmRequest): Promise<boolean> {
  openConfirm.value?.answer(false);
  return new Promise((resolve) => {
    openConfirm.value = {
      ...request,
      answer: (agreed) => {
        openConfirm.value = null;
        resolve(agreed);
      },
    };
  });
}

/** Отвечает отказом на открытый вопрос: его заслонило окно, которое важнее. */
export function dismissConfirm(): void {
  openConfirm.value?.answer(false);
}
