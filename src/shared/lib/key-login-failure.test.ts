/** Проверки отказа перейти на ключ: у каждой причины свои слова, а чужой текст остаётся подробностью. */
import { describe, expect, it } from "vitest";
import wire from "../../../src-tauri/src/app_error/wire.json";
import type { KeyLoginFailure, KeyLoginReason } from "../api/models";
import { setLanguage } from "../i18n";
import { describeKeyLogin, isKeyLoginFailure } from "./key-login-failure";

const reasons: KeyLoginReason[] = [
  "settingsChanged", "noKey", "noPublicHalf", "oldFormat", "phraseNeeded", "phraseWrong", "notCreated", "obstacle",
  "needsMore", "unfit", "restricted", "fileChanged", "writeLost", "loginFailed", "noShell", "notSaved",
];

/** Отказ с этой причиной. */
function failure(reason: KeyLoginReason, change: Partial<KeyLoginFailure> = {}): KeyLoginFailure {
  return { kind: "keyLoginFailed", reason, obstacle: null, verdict: null, connection: null, left: null, detail: "", ...change };
}

describe("key login failure", () => {
  it("names every reason in both languages and says how the app signs in now", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const words = reasons.map((reason) => describeKeyLogin(failure(reason)));
      expect(new Set(words.map(({ title }) => title)).size, language).toBe(reasons.length);
      for (const { title, lines } of words) {
        expect(title, language).not.toMatch(/keys\.switch|[{}]/u);
        expect(/[а-яё]/iu.test(title), title).toBe(language === "ru");
        expect(lines).toHaveLength(1);
      }
    }
  });

  it("points only the reasons about the passphrase to its field", () => {
    expect(reasons.filter((reason) => describeKeyLogin(failure(reason)).aboutPhrase)).toEqual(["phraseNeeded", "phraseWrong"]);
  });

  it("calls an obstacle certain only when it was found before the login", () => {
    setLanguage("en");
    const obstacle = { kind: "pubkeyOff" } as const;
    expect(describeKeyLogin(failure("obstacle", { obstacle })).lines[0]).toMatch(/^Signing in with a key/u);
    expect(describeKeyLogin(failure("loginFailed", { obstacle })).lines[0]).toMatch(/^The likely reason: /u);
  });

  it("reads the answer of the backend as it is sent", () => {
    setLanguage("en");
    const sent = wire.find(({ kind }) => kind === "keyLoginFailed");
    expect(isKeyLoginFailure(sent)).toBe(true);
    const { lines } = describeKeyLogin(sent);
    for (const words of ["2048 bits", "“Gate” rejected the login", "Permission denied", "/home/ann/.ssh/authorized_keys"]) expect(lines.join("\n")).toContain(words);
  });

  it("keeps the words of other sections and of unknown errors", () => {
    setLanguage("en");
    expect(describeKeyLogin({ kind: "keyFailed", reason: "noSpace", target: "", detail: "quota" })).toMatchObject({ aboutPhrase: false, lines: [expect.stringContaining("quota"), expect.anything()] });
    expect(describeKeyLogin({ kind: "message", message: "timed out" }).title).toBe("timed out");
    expect(isKeyLoginFailure({ kind: "keyLoginFailed", reason: "brandNew" })).toBe(false);
  });
});
