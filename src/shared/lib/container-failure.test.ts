/** Проверки отказа в действии с контейнером: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { ContainerReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeContainerFailure } from "./container-failure";

const reasons: ContainerReason[] = ["notFound", "inUse", "nameTaken", "invalidInput", "unavailable", "notRunning", "noShell", "sudoPassword", "failed"];

/** Название причины на языке интерфейса. */
function title(error: unknown, language: "ru" | "en"): string {
  setLanguage(language);
  const text = describeContainerFailure(error);
  return text.coded ? i18n.global.t(text.key, text.params) : text.detail;
}

describe("container failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      const titles = reasons.map((reason) => title({ kind: "containerFailed", reason, target: "web", detail: "", container: null }, language));
      expect(new Set(titles).size, language).toBe(reasons.length);
      for (const text of titles) {
        expect(text, language).not.toContain("containers.failure");
        expect(/[а-яё]/i.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("keeps the message of the program apart, whatever it says", () => {
    const text = describeContainerFailure({ kind: "containerFailed", reason: "failed", target: "web", detail: "CONTAINER_FAILED:{}", container: null });
    expect(text).toEqual({ coded: true, key: "containers.failure.failed", params: { target: "web" }, detail: "CONTAINER_FAILED:{}" });
  });

  it("shows a reason it does not know and any other error as text", () => {
    expect(describeContainerFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeContainerFailure({ kind: "containerFailed", reason: "brandNew", target: "web" }).coded).toBe(false);
  });
});
