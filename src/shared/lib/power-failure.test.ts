/** Проверки отказа по питанию: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { PowerReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describePowerFailure } from "./power-failure";
import { OperationCancelledError } from "./operation-queue";

const reasons: PowerReason[] = ["busy", "occupied", "changed", "noTimer", "held", "accessAtRisk", "badDelay", "needsRoot", "passwordMissing", "passwordRejected", "failed"];

describe("power failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = reasons.map((reason) => {
        const text = describePowerFailure({ kind: "powerFailed", reason, detail: "" });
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
    expect(describePowerFailure({ kind: "powerFailed", reason: "busy", detail: "apt-get" })).toMatchObject({ coded: true, detail: "apt-get" });
    expect(describePowerFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describePowerFailure({ kind: "powerFailed", reason: "brandNew" }).coded).toBe(false);
    expect(describePowerFailure(new OperationCancelledError())).toEqual({ coded: false, detail: "" });
  });
});
