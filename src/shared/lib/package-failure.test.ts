/** Проверки отказа по пакетам: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { PackageFailure, PackageReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { OperationCancelledError } from "./operation-queue";
import { describePackageFailure } from "./package-failure";

const reasons: PackageReason[] = [
  "needsRoot", "passwordMissing", "passwordRejected", "unsupported", "busy", "interrupted", "changed", "badName",
  "notFound", "held", "needed", "protected", "wouldRemove", "noSpace", "listsUnavailable", "rejected",
];

/** Отказ с этой причиной. */
function failure(reason: PackageReason, names: string[] = ["nginx", "curl"], detail = ""): PackageFailure {
  return { kind: "packageFailed", reason, names, detail };
}

/** Слова об отказе на выбранном языке. */
function words(error: PackageFailure): string {
  const text = describePackageFailure(error);
  return text.coded ? i18n.global.t(text.key, text.params) : "";
}

describe("package failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const titles = [...reasons.map((reason) => words(failure(reason))), words(failure("busy", [])), words(failure("unsupported", []))];
      expect(new Set(titles).size, language).toBe(reasons.length + 2);
      for (const text of titles) {
        expect(text, language).not.toMatch(/packages\.failure|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
      for (const reason of ["held", "needed", "protected", "wouldRemove", "notFound"] as const) expect(words(failure(reason)), reason).toContain("nginx, curl");
    }
  });

  it("keeps the words of the server and any other error as they are", () => {
    const text = describePackageFailure(failure("rejected", [], "E: no"));
    expect(text).toEqual({ coded: true, key: "packages.failure.rejected", params: { names: "" }, detail: "E: no" });
    expect(describePackageFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describePackageFailure({ kind: "packageFailed", reason: "brandNew", names: [] }).coded).toBe(false);
    // У отмены подробностей нет: её английский текст не для экрана.
    expect(describePackageFailure(new OperationCancelledError())).toEqual({ coded: false, detail: "" });
  });
});
