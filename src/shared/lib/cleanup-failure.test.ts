/** Проверки отказа по очистке: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { CleanupReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeCleanupFailure } from "./cleanup-failure";
import { OperationCancelledError } from "./operation-queue";

const reasons: CleanupReason[] = ["busy", "absent", "unavailable", "badKeep", "needsRoot", "passwordMissing", "passwordRejected", "failed"];

describe("cleanup failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = reasons.map((reason) => {
        const text = describeCleanupFailure({ kind: "cleanupFailed", reason, detail: "" });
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
    expect(describeCleanupFailure({ kind: "cleanupFailed", reason: "busy", detail: "apt-get" })).toMatchObject({ coded: true, detail: "apt-get" });
    expect(describeCleanupFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeCleanupFailure({ kind: "cleanupFailed", reason: "brandNew" }).coded).toBe(false);
    expect(describeCleanupFailure(new OperationCancelledError())).toEqual({ coded: false, detail: "" });
  });
});
