/** Проверки отказа в действии с файлом: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { FileReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeFileFailure, fileFailureOf } from "./file-failure";

const reasons: FileReason[] = [
  "notFound", "permissionDenied", "notDirectory", "exists", "invalidName", "invalidMode", "invalidOwner",
  "protectedPath", "tooLarge", "binary", "notUtf8", "mixedLineEndings", "unsupportedName", "cancelled", "other",
];

/** Название причины на языке интерфейса. */
function title(error: unknown, language: "ru" | "en"): string {
  setLanguage(language);
  const text = describeFileFailure(error);
  return text.coded ? i18n.global.t(text.key, text.params) : text.detail;
}

describe("file failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      const titles = reasons.map((reason) => title({ kind: "fileFailed", reason, path: "/srv/app.conf", detail: "" }, language));
      expect(new Set(titles).size, language).toBe(reasons.length);
      for (const text of titles) {
        expect(text, language).not.toContain("files.failure");
        expect(/[а-яё]/i.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("shows the path as it is and keeps the message of the server apart", () => {
    const error = { kind: "fileFailed", reason: "permissionDenied", path: "/etc/my file ", detail: "Permission denied" };
    expect(title(error, "ru")).toBe("Нет прав: /etc/my file ");
    const text = describeFileFailure(error);
    expect(text.coded && text.detail).toBe("Permission denied");
  });

  it("reads the failure a batch outcome stopped at", () => {
    expect(fileFailureOf({ reason: "notFound", path: "/a", detail: "" })?.reason).toBe("notFound");
  });

  it("shows an error without a known reason as its own text", () => {
    for (const error of [{ kind: "message", message: "disk on fire" }, "disk on fire", new Error("disk on fire")]) {
      expect(describeFileFailure(error)).toEqual({ coded: false, detail: "disk on fire" });
    }
    expect(fileFailureOf({ kind: "fileFailed", reason: "novel", path: "/a" })).toBeNull();
    expect(fileFailureOf({ kind: "connectionFailed", reason: "exists", path: "/a" })).toBeNull();
  });
});
