/**
 * Обновление экрана по расписанию: чтение сразу, затем через период после
 * конца предыдущего. Пока окно скрыто или экран снят, чтений нет.
 */
import { onBeforeUnmount, onMounted } from "vue";

/** Что расписанию нужно от окружения; в тестах подставляется своё. */
export interface PollingEnvironment {
  /** Видно ли окно приложения. */
  visible: () => boolean;
  setTimer: (run: () => void, delayMs: number) => number;
  clearTimer: (timer: number) => void;
}

/** Расписание чтений одного экрана. */
export interface Polling {
  /** Начинает читать: сразу, если окно видно. */
  start: () => void;
  /** Прекращает читать. Идущее чтение доходит до конца, но следующего не будет. */
  stop: () => void;
  /**
   * Читает сейчас и отсчитывает период заново. Пока идёт чтение, ничего не
   * делает: его ответ и так свежий.
   */
  refresh: () => void;
  /** Окно скрыли или показали. */
  visibilityChanged: () => void;
}

/**
 * Создаёт расписание. `read` обязан сам обработать свою ошибку; его отказ
 * расписание не останавливает. Новое чтение не начинается, пока идёт прежнее.
 */
export function createPolling(read: () => Promise<void>, periodMs: number, environment: PollingEnvironment): Polling {
  let active = false;
  let reading = false;
  let timer: number | undefined;

  /** Снимает ожидание следующего чтения. */
  function clear(): void {
    if (timer === undefined) return;
    environment.clearTimer(timer);
    timer = undefined;
  }

  /** Читает и после ответа назначает следующее чтение. */
  function run(): void {
    clear();
    if (!active || reading || !environment.visible()) return;
    reading = true;
    void read().catch(() => undefined).finally(() => {
      reading = false;
      if (active && environment.visible()) timer = environment.setTimer(run, periodMs);
    });
  }

  return {
    start() {
      active = true;
      run();
    },
    stop() {
      active = false;
      clear();
    },
    refresh: run,
    visibilityChanged() {
      if (environment.visible()) run();
      else clear();
    },
  };
}

/**
 * Обновляет экран, пока его компонент на странице и окно видно. Возвращает
 * функцию «прочитать сейчас».
 */
export function usePolling(read: () => Promise<void>, periodMs: number): { refresh: () => void } {
  const polling = createPolling(read, periodMs, {
    visible: () => document.visibilityState === "visible",
    setTimer: (run, delayMs) => window.setTimeout(run, delayMs),
    clearTimer: (timer) => { window.clearTimeout(timer); },
  });
  onMounted(() => {
    document.addEventListener("visibilitychange", polling.visibilityChanged);
    polling.start();
  });
  onBeforeUnmount(() => {
    document.removeEventListener("visibilitychange", polling.visibilityChanged);
    polling.stop();
  });
  return { refresh: polling.refresh };
}
