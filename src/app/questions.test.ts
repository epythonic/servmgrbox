/** Проверки вопросов операций: ответ доходит до того, кто спросил, а отказ от пароля — это отмена. */
import { afterEach, describe, expect, it } from "vitest";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { openQuestion, prompts, questionOpen } from "./questions";

const key = { host: "10.0.0.1", port: 22, keyType: "Ed25519" };

describe("questions of operations", () => {
  afterEach(() => { openQuestion.value = null; });

  it("give the answer to whoever asked and leave the screen", async () => {
    const trusted = prompts.trustHostKey({ ...key, fingerprint: "SHA256:X" }, "a");
    expect(openQuestion.value).toMatchObject({ kind: "trust", serverId: "a" });
    expect(questionOpen.value).toBe(true);
    openQuestion.value?.answer(true);
    await expect(trusted).resolves.toBe(true);
    expect(questionOpen.value).toBe(false);
    const replaced = prompts.replaceHostKey({ ...key, oldFingerprints: [], newFingerprint: "SHA256:Y" }, "a");
    openQuestion.value?.answer(false);
    await expect(replaced).resolves.toBe(false);
  });

  it("tell a new vault from a locked one, and a refusal is a cancellation", async () => {
    const locked = prompts.unlock({ kind: "masterPasswordRequired", message: "" });
    expect(openQuestion.value).toMatchObject({ kind: "unlock", setup: false });
    openQuestion.value?.answer(false);
    await expect(locked).rejects.toBeInstanceOf(OperationCancelledError);
    const setup = prompts.unlock({ kind: "masterPasswordSetupRequired", message: "" });
    expect(openQuestion.value).toMatchObject({ kind: "unlock", setup: true });
    openQuestion.value?.answer(true);
    await expect(setup).resolves.toBeUndefined();
  });
});
