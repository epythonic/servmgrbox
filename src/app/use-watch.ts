/**
 * Пользуются ли приложением: от этого зависит, когда хранилище паролей
 * запрётся само. Считаются только действия человека в окне; обновление экранов
 * и вывод терминала событий клавиатуры и мыши не создают.
 */

/** Не чаще раза за это время бэкенд узнаёт, что приложением пользуются. */
export const reportEveryMs = 15_000;
const signs = ["keydown", "pointerdown", "wheel"] as const;

/** Сообщает через `report` о клавишах, щелчках и прокрутке в окне. Возвращает отписку. */
export function watchUse(report: () => Promise<void>, now: () => number = Date.now): () => void {
  let reported = -Infinity;
  const noticed = (): void => {
    const time = now();
    // Часы могли перевести назад: ждать прежнего времени нельзя.
    if (time >= reported && time - reported < reportEveryMs) return;
    reported = time;
    void report().catch(() => { reported = -Infinity; });
  };
  for (const sign of signs) window.addEventListener(sign, noticed, { capture: true, passive: true });
  return () => { for (const sign of signs) window.removeEventListener(sign, noticed, { capture: true }); };
}
