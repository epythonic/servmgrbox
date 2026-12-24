/** Проверки отказа по SSH-ключам: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { KeyFailure, KeyReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeKeyFailure } from "./key-failure";

const reasons: KeyReason[] = [
  "notAKey", "truncated", "severalLines", "tooLong", "privateKey", "certificate", "badOptions", "unreadable",
  "tooLarge", "noSpace", "readOnly", "missingTool", "notWritten", "restored", "damaged", "unknown",
];

/** Отказ с этой причиной. */
function failure(reason: KeyReason, detail = ""): KeyFailure {
  return { kind: "keyFailed", reason, target: "/home/u/.ssh/authorized_keys", detail };
}

describe("key failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const titles = reasons.map((reason) => {
        const text = describeKeyFailure(failure(reason));
        return text.coded ? i18n.global.t(text.key, text.params) : "";
      });
      expect(new Set(titles).size, language).toBe(reasons.length);
      for (const text of titles) {
        expect(text, language).not.toMatch(/keys\.failure|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("keeps the words of the server and any other error as they are", () => {
    expect(describeKeyFailure(failure("noSpace", "KEY_FAILED:{}"))).toEqual({
      coded: true, key: "keys.failure.noSpace", params: { target: "/home/u/.ssh/authorized_keys" }, detail: "KEY_FAILED:{}",
    });
    expect(describeKeyFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeKeyFailure({ kind: "keyFailed", reason: "brandNew", target: "" }).coded).toBe(false);
  });
});
