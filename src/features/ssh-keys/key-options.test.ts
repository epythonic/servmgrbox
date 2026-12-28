/** Проверки выбора ключа для перехода: что показано, что можно выбрать и что уйдёт бэкенду. */
import { describe, expect, it } from "vitest";
import type { AgentKeyChoice, LoginKeyFile, LoginKeyState } from "@/shared/api/models";
import { asksPhrase, choiceOf, keyOptions } from "./key-options";
import { phraseProblem } from "./new-key";

/** Ключ из файла в этом состоянии. */
function file(name: string, state: LoginKeyState = "ready"): LoginKeyFile {
  return { path: `/k/${name}`, name, algorithm: "ssh-ed25519", fingerprint: `SHA256:${name}`, state };
}

/** Ключ агента с этим отпечатком. */
function agentKey(name: string, usage: AgentKeyChoice["usage"] = "usable"): AgentKeyChoice {
  return { publicKey: `ssh-ed25519 AAAA ${name}`, name, algorithm: "ssh-ed25519", fingerprint: `SHA256:${name}`, usage };
}

describe("key options", () => {
  it("shows a key of the agent once when its file opens without a question", () => {
    const names = (state: LoginKeyState): string[] => keyOptions([file("one", state)], [agentKey("one"), agentKey("two")]).map(({ kind, name }) => `${kind}:${name}`);
    expect(names("ready")).toEqual(["file:one", "agent:two"]);
    expect(names("phraseSaved")).toEqual(["file:one", "agent:two"]);
    // Фразу могли забыть, а у агента ключ уже открыт.
    expect(names("needsPhrase")).toEqual(["file:one", "agent:one", "agent:two"]);
    expect(names("oldFormat")).toEqual(["file:one", "agent:one", "agent:two"]);
  });

  it("keeps the keys that will not do, but closed", () => {
    const states: LoginKeyState[] = ["ready", "needsPhrase", "phraseSaved", "phraseUnknown", "noPublicHalf", "oldFormat"];
    const options = keyOptions(states.map((state) => file(state, state)), [agentKey("signed", "certificate")]);
    expect(options.filter(({ usable }) => !usable).map(({ name }) => name)).toEqual(["noPublicHalf", "oldFormat", "signed"]);
    expect(states.filter((state) => asksPhrase(file("x", state)))).toEqual(["needsPhrase", "phraseUnknown"]);
  });

  it("sends a passphrase only when it was asked for and entered", () => {
    const chosen = (state: LoginKeyState, phrase: string): unknown => keyOptions([file("one", state)], []).map((option) => choiceOf(option, phrase))[0];
    expect(chosen("needsPhrase", "words")).toEqual({ kind: "file", path: "/k/one", phrase: "words" });
    expect(chosen("phraseUnknown", "")).toEqual({ kind: "file", path: "/k/one", phrase: null });
    expect(chosen("ready", "left from another key")).toEqual({ kind: "file", path: "/k/one", phrase: null });
    expect(keyOptions([], [agentKey("two")]).map((option) => choiceOf(option, "words"))).toEqual([{ kind: "agent", publicKey: "ssh-ed25519 AAAA two" }]);
  });
});

describe("a passphrase of a new key", () => {
  it("is entered twice or refused by choice", () => {
    expect(phraseProblem({ phrase: "", repeated: "", bare: false })).toEqual({ field: "phrase", reason: "empty" });
    expect(phraseProblem({ phrase: "one", repeated: "two", bare: false })).toEqual({ field: "repeated", reason: "different" });
    expect(phraseProblem({ phrase: "one", repeated: "one", bare: false })).toBeNull();
    expect(phraseProblem({ phrase: "", repeated: "", bare: true })).toBeNull();
  });
});
