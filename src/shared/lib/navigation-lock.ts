/**
 * Замок навигации: пока у экрана открыто окно с несохранённым или
 * незавершённым, каркас не даёт уйти в другой раздел, на другую вкладку и
 * открыть палитру. Замок держит окно, а не экран: его нужно снять, когда окно
 * исчезает, по любой причине.
 */
import { computed, shallowRef } from "vue";

/** Один удерживающий: окно экрана. */
interface Hold {
  /** Есть ли в окне текст, который пропадёт при закрытии приложения. */
  unsaved: () => boolean;
}

const holds = shallowRef<ReadonlySet<Hold>>(new Set());

/** Запрещена ли сейчас навигация окнами экранов. */
export const navigationHeld = computed(() => holds.value.size > 0);

/**
 * Запрещает навигацию и возвращает функцию, которая снимает запрет. Вызывать
 * её можно сколько угодно раз. `unsaved` спрашивают перед закрытием окна
 * приложения: `true` — закрытие потеряет набранное.
 */
export function holdNavigation(unsaved: () => boolean = () => false): () => void {
  const hold: Hold = { unsaved };
  holds.value = new Set([...holds.value, hold]);
  return () => {
    if (!holds.value.has(hold)) return;
    const next = new Set(holds.value);
    next.delete(hold);
    holds.value = next;
  };
}

/** Есть ли в открытых окнах экранов несохранённый текст. */
export function hasUnsavedWork(): boolean {
  return [...holds.value].some((hold) => hold.unsaved());
}
