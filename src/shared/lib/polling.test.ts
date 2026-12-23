/** Проверки расписания чтений: без наложения, с паузой при скрытом окне и чтением по просьбе. */
import { describe, expect, it } from "vitest";
import { createPolling } from "./polling";

/** Расписание с подставным временем и чтением, на которое тест отвечает сам. */
function setup(period = 5000) {
  let visible = true;
  let timers: { id: number; at: number; run: () => void }[] = [];
  let clock = 0;
  let ids = 0;
  /** Чтения, которые ещё идут: способ закончить каждое. */
  const pending: { finish: () => void; fail: () => void }[] = [];
  let reads = 0;
  const polling = createPolling(
    () => new Promise<void>((resolve, reject) => {
      reads += 1;
      pending.push({ finish: resolve, fail: () => { reject(new Error("boom")); } });
    }),
    period,
    {
      visible: () => visible,
      setTimer: (run, delayMs) => { timers.push({ id: (ids += 1), at: clock + delayMs, run }); return ids; },
      clearTimer: (id) => { timers = timers.filter((timer) => timer.id !== id); },
    },
  );
  /** Заканчивает идущее чтение и даёт расписанию это заметить. */
  const answer = async (failed = false): Promise<void> => {
    const read = pending.shift();
    if (failed) read?.fail();
    else read?.finish();
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  };
  /** Проходит время: срабатывают назначенные чтения. */
  const advance = (ms: number): void => {
    clock += ms;
    for (const timer of timers.filter((item) => item.at <= clock)) {
      timers = timers.filter((item) => item !== timer);
      timer.run();
    }
  };
  const show = (value: boolean): void => { visible = value; polling.visibilityChanged(); };
  return { polling, answer, advance, show, reads: () => reads, waiting: () => timers.length };
}

describe("polling", () => {
  it("reads at once and then one period after the answer", async () => {
    const { polling, answer, advance, reads } = setup();
    polling.start();
    expect(reads()).toBe(1);
    advance(60000);
    // Ответа ещё нет: сколько бы ни прошло времени, второе чтение не начинается.
    expect(reads()).toBe(1);
    await answer();
    advance(4999);
    expect(reads()).toBe(1);
    advance(1);
    expect(reads()).toBe(2);
  });

  it("goes on after a read that failed", async () => {
    const { polling, answer, advance, reads } = setup();
    polling.start();
    await answer(true);
    advance(5000);
    expect(reads()).toBe(2);
  });

  it("pauses while the window is hidden and reads when it is back", async () => {
    const { polling, answer, advance, show, reads, waiting } = setup();
    polling.start();
    await answer();
    show(false);
    expect(waiting()).toBe(0);
    advance(60000);
    expect(reads()).toBe(1);
    show(true);
    expect(reads()).toBe(2);
    // Окно скрыли во время чтения: оно доходит до конца, но следующего нет.
    show(false);
    await answer();
    advance(60000);
    expect(reads()).toBe(2);
    show(true);
    expect(reads()).toBe(3);
  });

  it("does not start while the window is hidden", () => {
    const { polling, show, reads } = setup();
    show(false);
    polling.start();
    expect(reads()).toBe(0);
    show(true);
    expect(reads()).toBe(1);
  });

  it("reads on request and counts the period again", async () => {
    const { polling, answer, advance, reads } = setup();
    polling.start();
    await answer();
    advance(3000);
    polling.refresh();
    expect(reads()).toBe(2);
    // Просьба во время чтения второго чтения не начинает.
    polling.refresh();
    expect(reads()).toBe(2);
    await answer();
    advance(4999);
    expect(reads()).toBe(2);
    advance(1);
    expect(reads()).toBe(3);
  });

  it("stops for good when the screen is gone", async () => {
    const { polling, answer, advance, show, reads, waiting } = setup();
    polling.start();
    polling.stop();
    await answer();
    advance(60000);
    show(true);
    polling.refresh();
    expect(reads()).toBe(1);
    expect(waiting()).toBe(0);
  });
});
