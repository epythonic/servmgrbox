/** Проверки отказа по процессу: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { ProcessFailure, ProcessReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { OperationCancelledError } from "./operation-queue";
import { describeProcessFailure } from "./process-failure";

const reasons: ProcessReason[] = ["gone", "zombie", "init", "kernel", "cutsAccess", "needsRoot", "passwordMissing", "passwordRejected", "failed"];

/** Отказ с этой причиной. */
function failure(reason: ProcessReason, detail = ""): ProcessFailure {
  return { kind: "processFailed", reason, detail };
}

describe("process failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = reasons.map((reason) => {
        const text = describeProcessFailure(failure(reason));
        return text.coded ? i18n.global.t(text.key, { process: "nginx" }) : "";
      });
      expect(new Set(texts).size, language).toBe(reasons.length);
      for (const text of texts) {
        expect(text, language).not.toMatch(/processes\.failure|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("keeps the words of the server and any other error as they are", () => {
    expect(describeProcessFailure(failure("failed", "not permitted"))).toEqual({ coded: true, key: "processes.failure.failed", detail: "not permitted" });
    expect(describeProcessFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeProcessFailure({ kind: "processFailed", reason: "brandNew" }).coded).toBe(false);
    expect(describeProcessFailure(new OperationCancelledError())).toEqual({ coded: false, detail: "" });
  });
});
