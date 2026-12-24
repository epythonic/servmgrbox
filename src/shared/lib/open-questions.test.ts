/** Проверки счёта открытых вопросов: вопрос считается открытым, пока на него не ответили, чем бы он ни кончился. */
import { describe, expect, it } from "vitest";
import { questionOpen, whileAsking } from "./open-questions";

describe("open questions", () => {
  it("is open until every question is answered", async () => {
    let answerFirst: (value: boolean) => void = () => undefined;
    const first = whileAsking(() => new Promise<boolean>((resolve) => { answerFirst = resolve; }));
    const second = whileAsking(() => Promise.reject(new Error("refused")));
    expect(questionOpen.value).toBe(true);
    await expect(second).rejects.toThrow("refused");
    expect(questionOpen.value).toBe(true);
    answerFirst(true);
    expect(await first).toBe(true);
    expect(questionOpen.value).toBe(false);
  });
});
