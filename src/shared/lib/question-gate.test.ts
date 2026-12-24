/** Проверки ворот вопросов: один вопрос за раз, без повторов и без лишних окон. */
import { describe, expect, it, vi } from "vitest";
import { OperationCancelledError } from "./operation-queue";
import { createQuestionGate, QuestionRefusedError, type GateDependencies } from "./question-gate";

/** Ошибка бэкенда: хранилище паролей заперто. */
const locked = { kind: "masterPasswordRequired", message: "Unlock the vault" };
/** Ошибка бэкенда: ключ сервера ещё не записан. */
const unknownKey = (host: string, fingerprint: string) => ({ kind: "hostKeyUnknown", host, port: 22, keyType: "Ed25519", fingerprint });
/** Ошибка бэкенда: ключ сервера изменился. */
const changedKey = { kind: "hostKeyMismatch", host: "web", port: 22, keyType: "Ed25519", oldFingerprints: ["SHA256:OLD"], newFingerprint: "SHA256:NEW" };

/** Ворота с окнами, на которые тест отвечает заранее заданным образом. По умолчанию пользователь со всем согласен. */
function setup(answers: Partial<GateDependencies> = {}) {
  const dependencies = {
    unlock: vi.fn<GateDependencies["unlock"]>(answers.unlock ?? (() => Promise.resolve())),
    trustHostKey: vi.fn<GateDependencies["trustHostKey"]>(answers.trustHostKey ?? (() => Promise.resolve(true))),
    replaceHostKey: vi.fn<GateDependencies["replaceHostKey"]>(answers.replaceHostKey ?? (() => Promise.resolve(true))),
    acceptHostKey: vi.fn<GateDependencies["acceptHostKey"]>(answers.acceptHostKey ?? (() => Promise.resolve())),
    replaceKnownHostKey: vi.fn<GateDependencies["replaceKnownHostKey"]>(answers.replaceKnownHostKey ?? (() => Promise.resolve())),
  } satisfies GateDependencies;
  return { gate: createQuestionGate(dependencies), ...dependencies };
}

/** Команда, которая отвечает этими ошибками по порядку, а затем выполняется. */
function failingWith(...errors: unknown[]) {
  const pending = [...errors];
  return vi.fn(() => (pending.length ? Promise.reject(pending.shift()) : Promise.resolve("done")));
}

describe("question gate", () => {
  it("passes through what needs no answer", async () => {
    const { gate, unlock } = setup();
    await expect(gate.attempt(() => Promise.resolve(1), "a")).resolves.toBe(1);
    await expect(gate.attempt(() => Promise.reject(new Error("No route to host")), "a")).rejects.toThrow("No route to host");
    expect(unlock).not.toHaveBeenCalled();
  });

  it("asks for the master password once for two operations", async () => {
    let unlocked = false;
    const { gate, unlock } = setup({ unlock: () => { unlocked = true; return Promise.resolve(); } });
    const call = vi.fn(() => (unlocked ? Promise.resolve("done") : Promise.reject(locked)));
    await expect(Promise.all([gate.attempt(call, "a"), gate.attempt(call, "b")])).resolves.toEqual(["done", "done"]);
    expect(unlock).toHaveBeenCalledTimes(1);
  });

  it("does not ask for the master password twice in one attempt", async () => {
    const { gate, unlock } = setup();
    await expect(gate.attempt(failingWith(locked, locked), "a")).rejects.toBe(locked);
    expect(unlock).toHaveBeenCalledTimes(1);
  });

  it("stops every waiting operation when the user refuses the host key, and asks again next time", async () => {
    const { gate, trustHostKey, acceptHostKey } = setup({ trustHostKey: () => Promise.resolve(false) });
    const call = vi.fn(() => Promise.reject(unknownKey("web", "SHA256:WEB")));
    const results = await Promise.allSettled([gate.attempt(call, "a"), gate.attempt(call, "a")]);
    expect(results.map((result) => result.status === "rejected" && result.reason instanceof OperationCancelledError)).toEqual([true, true]);
    // Отказ отличим от обычной отмены у обеих команд, хотя спросили один раз.
    expect(results.map((result) => result.status === "rejected" && result.reason instanceof QuestionRefusedError)).toEqual([true, true]);
    expect(trustHostKey).toHaveBeenCalledTimes(1);
    expect(acceptHostKey).not.toHaveBeenCalled();

    await expect(gate.attempt(call, "a")).rejects.toBeInstanceOf(OperationCancelledError);
    expect(trustHostKey).toHaveBeenCalledTimes(2);
  });

  it("saves the key the user agreed to and lets the waiting operation retry without a question", async () => {
    let trusted = false;
    const { gate, trustHostKey, acceptHostKey } = setup({ acceptHostKey: () => { trusted = true; return Promise.resolve(); } });
    const question = unknownKey("web", "SHA256:WEB");
    const call = vi.fn(() => (trusted ? Promise.resolve("done") : Promise.reject(question)));
    await expect(Promise.all([gate.attempt(call, "a"), gate.attempt(call, "a")])).resolves.toEqual(["done", "done"]);
    expect(trustHostKey).toHaveBeenCalledTimes(1);
    expect(trustHostKey).toHaveBeenCalledWith({ host: "web", port: 22, keyType: "Ed25519", fingerprint: "SHA256:WEB" }, "a");
    expect(acceptHostKey).toHaveBeenCalledTimes(1);
  });

  it("asks about the bastion and then about the target", async () => {
    const { gate, trustHostKey } = setup();
    await expect(gate.attempt(failingWith(unknownKey("gate", "SHA256:GATE"), unknownKey("web", "SHA256:WEB")), "a")).resolves.toBe("done");
    expect(trustHostKey.mock.calls.map(([question]) => question.host)).toEqual(["gate", "web"]);
  });

  it("does not repeat a question whose answer did not help", async () => {
    const { gate, trustHostKey } = setup();
    const question = unknownKey("web", "SHA256:WEB");
    await expect(gate.attempt(failingWith(question, question), "a")).rejects.toThrow("still not trusted");
    expect(trustHostKey).toHaveBeenCalledTimes(1);
  });

  it("replaces a changed key only after the user agreed", async () => {
    const { gate, replaceKnownHostKey } = setup();
    await expect(gate.attempt(failingWith(changedKey), "a")).resolves.toBe("done");
    expect(replaceKnownHostKey).toHaveBeenCalledWith("a", { host: "web", port: 22, keyType: "Ed25519", oldFingerprints: ["SHA256:OLD"], newFingerprint: "SHA256:NEW" });

    const refusing = setup({ replaceHostKey: () => Promise.resolve(false) });
    await expect(refusing.gate.attempt(failingWith(changedKey), "a")).rejects.toBeInstanceOf(OperationCancelledError);
    expect(refusing.replaceKnownHostKey).not.toHaveBeenCalled();
  });

  it("asks nothing for a result nobody waits for", async () => {
    const { gate, trustHostKey } = setup();
    await expect(gate.attempt(failingWith(unknownKey("web", "SHA256:WEB")), "a", () => false)).rejects.toBeInstanceOf(OperationCancelledError);
    expect(trustHostKey).not.toHaveBeenCalled();
  });

  it("does not run a command that was cancelled while its question was open", async () => {
    let wanted = true;
    // Пользователь отменил операцию в списке, а потом всё же ответил на её вопрос.
    const { gate, acceptHostKey } = setup({ trustHostKey: () => { wanted = false; return Promise.resolve(true); } });
    const call = failingWith(unknownKey("web", "SHA256:WEB"));
    await expect(gate.attempt(call, "a", () => wanted)).rejects.toBeInstanceOf(OperationCancelledError);
    expect(call).toHaveBeenCalledTimes(1);
    // Ключ пользователь видел и принял: согласие остаётся в силе для следующей команды.
    expect(acceptHostKey).toHaveBeenCalledTimes(1);
  });

  it("shows one window at a time", async () => {
    let open = 0;
    let most = 0;
    const trustHostKey = async (): Promise<boolean> => {
      open += 1;
      most = Math.max(most, open);
      await Promise.resolve();
      open -= 1;
      return true;
    };
    const { gate } = setup({ trustHostKey });
    await Promise.all([
      gate.attempt(failingWith(unknownKey("one", "SHA256:1")), "a"),
      gate.attempt(failingWith(unknownKey("two", "SHA256:2")), "b"),
      gate.attempt(failingWith(unknownKey("three", "SHA256:3")), "c"),
    ]);
    expect(most).toBe(1);
  });

  it("refuses to save a key for a command that names no server", async () => {
    const { gate, trustHostKey } = setup();
    const question = unknownKey("web", "SHA256:WEB");
    await expect(gate.attempt(failingWith(question))).rejects.toBe(question);
    expect(trustHostKey).not.toHaveBeenCalled();
  });
});
