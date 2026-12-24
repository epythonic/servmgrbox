/** Проверки отказа по crontab: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { CronFailure, CronReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeCronFailure } from "./cron-failure";

const reasons: CronReason[] = [
  "fieldCount", "nickname", "field", "command", "notText", "readOnly", "noCrontab", "unreadable",
  "tooLarge", "missingTool", "notSent", "rejected", "restored", "damaged", "unknown",
];

/** Отказ с этой причиной. */
function failure(reason: CronReason, change: Partial<CronFailure> = {}): CronFailure {
  return { kind: "cronFailed", reason, target: "24", detail: "", field: null, hint: null, ...change };
}

describe("cron failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const titles = reasons.map((reason) => {
        const text = describeCronFailure(failure(reason));
        return text.coded ? i18n.global.t(text.key, { ...text.params, field: "" }) : "";
      });
      expect(new Set(titles).size, language).toBe(reasons.length);
      for (const text of titles) {
        expect(text, language).not.toMatch(/cron\.failure|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("names the field and gives the advice", () => {
    const hint = { kind: "stepNeedsRange", suggestion: "5-59/15" } as const;
    expect(describeCronFailure(failure("field", { field: "minute", hint, detail: "CRON_FAILED:{}" }))).toEqual({
      coded: true, key: "cron.failure.field", params: { target: "24" }, field: "cron.field.minute",
      hint: { key: "cron.hint.stepNeedsRange", params: { suggestion: "5-59/15" } }, detail: "CRON_FAILED:{}",
    });
  });

  it("shows any other error as it is", () => {
    expect(describeCronFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeCronFailure({ kind: "cronFailed", reason: "brandNew", target: "" }).coded).toBe(false);
  });
});
