/** Проверки отказа по учётным записям: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { AccountFailure, AccountReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeAccountFailure } from "./account-failure";

const reasons: AccountReason[] = [
  "needsRoot", "passwordMissing", "passwordRejected", "badName", "nameTaken", "groupNameTaken", "badHome", "homeExists",
  "homeParentMissing", "badShell", "shellMissing", "ownShell", "badPassword", "groupMissing", "isRoot", "isActive",
  "isSystem", "isNetwork", "busy", "primaryGroup", "adminGroup", "toolMissing", "changed", "notApplied", "rejected", "notStarted",
];

/** Отказ с этой причиной. */
function failure(reason: AccountReason, detail = ""): AccountFailure {
  return { kind: "accountFailed", reason, target: "ann", detail };
}

describe("account failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const titles = reasons.map((reason) => {
        const text = describeAccountFailure(failure(reason));
        return text.coded ? i18n.global.t(text.key, text.params) : "";
      });
      expect(new Set(titles).size, language).toBe(reasons.length);
      for (const text of titles) {
        expect(text, language).not.toMatch(/accounts\.failure|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("keeps the words of the server and any other error as they are", () => {
    expect(describeAccountFailure(failure("rejected", "useradd: no"))).toEqual({
      coded: true, key: "accounts.failure.rejected", params: { target: "ann" }, detail: "useradd: no",
    });
    expect(describeAccountFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeAccountFailure({ kind: "accountFailed", reason: "brandNew", target: "" }).coded).toBe(false);
  });
});
