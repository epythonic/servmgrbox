/** Проверки вопросов каркаса: одиночный вопрос и вопросы по очереди. */
import { describe, expect, it } from "vitest";
import { confirmAction, confirmInTurn, openConfirm, type ConfirmRequest } from "./confirm";

/** Вопрос с этим заголовком. */
function question(title: string): ConfirmRequest {
  return { title, text: [], confirmLabel: "yes", cancelLabel: "no" };
}

/** Даёт очереди вопросов сделать следующий шаг. */
async function settle(): Promise<void> {
  for (let step = 0; step < 5; step += 1) await Promise.resolve();
}

describe("confirm", () => {
  it("answers the previous single question with a refusal", async () => {
    const first = confirmAction(question("first"));
    const second = confirmAction(question("second"));
    expect(await first).toBe(false);
    expect(openConfirm.value?.title).toBe("second");
    openConfirm.value?.answer(true);
    expect(await second).toBe(true);
    expect(openConfirm.value).toBeNull();
  });

  it("asks queued questions one at a time and keeps every answer", async () => {
    const answers = [confirmInTurn(question("a")), confirmInTurn(question("b")), confirmInTurn(question("c"))];
    await settle();
    expect(openConfirm.value?.title).toBe("a");
    openConfirm.value?.answer(true);
    await settle();
    expect(openConfirm.value?.title).toBe("b");
    openConfirm.value?.answer(false);
    await settle();
    expect(openConfirm.value?.title).toBe("c");
    openConfirm.value?.answer(true);
    expect(await Promise.all(answers)).toEqual([true, false, true]);
    expect(openConfirm.value).toBeNull();
  });

  it("does not show a queued question nobody needs any more", async () => {
    let wanted = true;
    const first = confirmInTurn(question("first"));
    const stale = confirmInTurn(question("stale"), () => wanted);
    const last = confirmInTurn(question("last"));
    await settle();
    wanted = false;
    openConfirm.value?.answer(true);
    await settle();
    expect(openConfirm.value?.title).toBe("last");
    openConfirm.value?.answer(true);
    expect(await Promise.all([first, stale, last])).toEqual([true, false, true]);
  });
});
