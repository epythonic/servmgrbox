/** Проверки отказа по команде: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { CommandFailure, CommandReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeCommandFailure } from "./command-failure";
import { OperationCancelledError } from "./operation-queue";

const reasons: CommandReason[] = ["empty", "tooLong", "badText", "needsRoot", "passwordMissing", "passwordRejected", "noSetsid", "notStarted"];

/** Отказ с этой причиной. */
function failure(reason: CommandReason, detail = ""): CommandFailure {
  return { kind: "commandFailed", reason, field: null, detail };
}

describe("command failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = reasons.map((reason) => {
        const text = describeCommandFailure(failure(reason));
        return text.coded ? i18n.global.t(text.key) : "";
      });
      expect(new Set(texts).size, language).toBe(reasons.length);
      for (const text of texts) {
        expect(text, language).not.toMatch(/commands\.failure|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("keeps the words of the server and any other error as they are", () => {
    expect(describeCommandFailure(failure("needsRoot", "not in sudoers"))).toEqual({ coded: true, key: "commands.failure.needsRoot", detail: "not in sudoers" });
    expect(describeCommandFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeCommandFailure({ kind: "commandFailed", reason: "brandNew" }).coded).toBe(false);
    expect(describeCommandFailure(new OperationCancelledError())).toEqual({ coded: false, detail: "" });
  });
});
