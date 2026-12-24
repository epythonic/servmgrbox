/** Запись состояния, которое меняется чаще, чем успевает сохраниться. */

/**
 * Возвращает функцию записи. Одновременно идёт не больше одной записи; пока
 * она идёт, запоминается только последнее значение, и оно пишется следом.
 * Поэтому в базе в конце всегда последнее состояние, а не то, чья запись
 * дольше шла. `onError` вызывается один раз, до следующей удачной записи.
 */
export function createLatestSaver<T>(save: (value: T) => Promise<void>, onError: (error: unknown) => void): (value: T) => void {
  let pending: { value: T } | null = null;
  let running = false;
  let failed = false;

  /** Пишет значения по одному, пока не кончатся. */
  const run = async (): Promise<void> => {
    running = true;
    while (pending) {
      const { value } = pending;
      pending = null;
      try {
        await save(value);
        failed = false;
      } catch (error) {
        if (!failed) onError(error);
        failed = true;
      }
    }
    running = false;
  };

  return (value) => {
    pending = { value };
    if (!running) void run();
  };
}
