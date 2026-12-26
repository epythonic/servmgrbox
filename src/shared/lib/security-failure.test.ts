/** Проверки отказа изменить автоматические обновления: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { SecurityReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeSecurityFailure } from "./security-failure";
import { OperationCancelledError } from "./operation-queue";

const reasons: SecurityReason[] = ["unsupported", "programMissing", "changed", "needsRoot", "passwordMissing", "passwordRejected", "failed"];

describe("security failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = reasons.map((reason) => {
        const text = describeSecurityFailure({ kind: "securityFailed", reason, detail: "" });
        return text.coded ? i18n.global.t(text.key) : "";
      });
      expect(new Set(texts).size, language).toBe(reasons.length);
      for (const text of texts) {
        expect(text, language).not.toMatch(/failure\.|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("keeps the words of the server and any other error as they are", () => {
    expect(describeSecurityFailure({ kind: "securityFailed", reason: "failed", detail: "read-only" })).toMatchObject({ coded: true, detail: "read-only" });
    expect(describeSecurityFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeSecurityFailure({ kind: "securityFailed", reason: "brandNew" }).coded).toBe(false);
    expect(describeSecurityFailure(new OperationCancelledError())).toEqual({ coded: false, detail: "" });
  });
});
