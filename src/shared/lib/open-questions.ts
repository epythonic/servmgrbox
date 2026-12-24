/**
 * Сколько вопросов операций сейчас на экране (мастер-пароль, ключ сервера).
 * Вопрос показывает другой слой интерфейса, чем окна экранов, и системное
 * окно `<dialog>` заслонило бы его и не дало бы ответить. Поэтому окна
 * спрашивают отсюда, не пора ли им уступить место.
 */
import { computed, shallowRef } from "vue";

const open = shallowRef(0);

/** На экране есть вопрос операции. */
export const questionOpen = computed(() => open.value > 0);

/** Отмечает, что вопрос на экране, пока обещание не завершится. */
export async function whileAsking<T>(question: () => Promise<T>): Promise<T> {
  open.value += 1;
  try {
    return await question();
  } finally {
    open.value -= 1;
  }
}
