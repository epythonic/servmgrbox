/** Проверки отказа в действии с проектом Compose: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { ComposeReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeComposeFailure } from "./compose-failure";

const reasons: ComposeReason[] = ["notFound", "noFile", "invalidFile", "occupied", "changed", "invalidInput", "unavailable", "noCompose", "failed"];

/** Название причины на языке интерфейса. */
function title(error: unknown, language: "ru" | "en"): string {
  setLanguage(language);
  const text = describeComposeFailure(error);
  return text.coded ? i18n.global.t(text.key, text.params) : text.detail;
}

describe("compose failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      const titles = reasons.map((reason) => title({ kind: "composeFailed", reason, target: "shop", detail: "", changes: null, project: null }, language));
      expect(new Set(titles).size, language).toBe(reasons.length);
      for (const text of titles) {
        expect(text, language).not.toContain("compose.failure");
        expect(/[а-яё]/i.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("keeps the message of the program apart, whatever it says", () => {
    const text = describeComposeFailure({ kind: "composeFailed", reason: "failed", target: "shop", detail: "COMPOSE_FAILED:{}", changes: null, project: null });
    expect(text).toEqual({ coded: true, key: "compose.failure.failed", params: { target: "shop" }, detail: "COMPOSE_FAILED:{}" });
  });

  it("shows a reason it does not know and any other error as text", () => {
    expect(describeComposeFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeComposeFailure({ kind: "composeFailed", reason: "brandNew", target: "shop" }).coded).toBe(false);
  });
});
