/** Проверки отказа в действии со службой: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { ServiceReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeServiceFailure } from "./service-failure";

const reasons: ServiceReason[] = ["notFound", "masked", "failed", "accessUnit", "configInvalid", "invalidName", "noSystemd"];

/** Название причины на языке интерфейса. */
function title(error: unknown, language: "ru" | "en"): string {
  setLanguage(language);
  const text = describeServiceFailure(error);
  return text.coded ? i18n.global.t(text.key, text.params) : text.detail;
}

describe("service failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      const titles = reasons.map((reason) => title({ kind: "serviceFailed", reason, unit: "web.service", detail: "", profile: null }, language));
      expect(new Set(titles).size, language).toBe(reasons.length);
      for (const text of titles) {
        expect(text, language).not.toContain("services.failure");
        expect(/[а-яё]/i.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("keeps the message of systemd apart, whatever it says", () => {
    const text = describeServiceFailure({ kind: "serviceFailed", reason: "failed", unit: "web.service", detail: "SERVICE_FAILED:{}", profile: null });
    expect(text).toEqual({ coded: true, key: "services.failure.failed", params: { unit: "web.service" }, detail: "SERVICE_FAILED:{}" });
  });

  it("shows a reason it does not know and any other error as text", () => {
    expect(describeServiceFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeServiceFailure({ kind: "serviceFailed", reason: "brandNew", unit: "a.service" }).coded).toBe(false);
  });
});
