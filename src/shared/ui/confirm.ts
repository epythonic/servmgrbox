/**
 * Вопрос каркаса с двумя ответами: «да, сделать» и «нет, оставить». Окно одно
 * на всё приложение; показывает его корень интерфейса, а задать вопрос может
 * любой код каркаса, в том числе хранилище, у которого своего окна нет.
 */
import { shallowRef, watch } from "vue";

/** Что спросить. */
export interface ConfirmRequest {
  title: string;
  /** Абзацы объяснения: что произойдёт после согласия. */
  text: readonly string[];
  /** Подпись кнопки согласия: само действие, а не «ОК». */
  confirmLabel: string;
  cancelLabel: string;
  /**
   * Согласие может стоить доступа к серверу: кнопка согласия красная, а
   * главная кнопка вопроса — отказ.
   */
  danger?: boolean;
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

/** Конец последнего вопроса, заданного по очереди: следующий ждёт его. */
let turn: Promise<unknown> = Promise.resolve();

/** Ждёт, пока на экране не останется вопроса, кем бы он ни был задан. */
function untilFree(): Promise<void> {
  if (!openConfirm.value) return Promise.resolve();
  return new Promise((resolve) => {
    const stop = watch(openConfirm, (open) => {
      if (open) return;
      stop();
      resolve();
    }, { flush: "sync" });
  });
}

/**
 * Задаёт вопрос в свою очередь: несколько таких вопросов показываются по
 * одному, и ни один не отвечает на другой отказом. Так спрашивают, когда
 * вопросы приходят пачкой, например о замене каждого из загружаемых файлов.
 * `stillWanted` проверяется, когда очередь дошла: если ответ уже не нужен
 * (открыт другой сервер или папка), вопрос не показывается и считается
 * отказом.
 *
 * Вопрос ждёт и того, что уже на экране, даже заданного не по очереди: иначе
 * он сменил бы его на глазах, и щелчок, нацеленный на «Удалить», пришёлся бы
 * на «Заменить».
 */
export function confirmInTurn(request: ConfirmRequest, stillWanted: () => boolean = () => true): Promise<boolean> {
  const answer = turn.then(untilFree).then(() => (stillWanted() ? confirmAction(request) : false));
  turn = answer;
  return answer;
}

/** Отвечает отказом на открытый вопрос: его заслонило окно, которое важнее. */
export function dismissConfirm(): void {
  openConfirm.value?.answer(false);
}
