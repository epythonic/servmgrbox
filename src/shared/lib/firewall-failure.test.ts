/** Проверки отказа по файрволу: код причины даёт текст на обоих языках, остальное показано как есть. */
import { describe, expect, it } from "vitest";
import type { FirewallFailure, FirewallReason } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { describeFirewallFailure } from "./firewall-failure";

const reasons: FirewallReason[] = [
  "notInstalled", "needsRoot", "passwordMissing", "passwordRejected", "badPort", "badSource", "sshPortChanged",
  "changed", "notApplied", "notRemovable", "rollbackUnavailable", "rollbackPending", "rejected", "notStarted", "unreadable",
];

/** Отказ с этой причиной. */
function failure(reason: FirewallReason, detail = ""): FirewallFailure {
  return { kind: "firewallFailed", reason, target: "2222", detail };
}

describe("firewall failure", () => {
  it("names every reason in both languages and its own way", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const titles = reasons.map((reason) => {
        const text = describeFirewallFailure(failure(reason));
        return text.coded ? i18n.global.t(text.key, text.params) : "";
      });
      expect(new Set(titles).size, language).toBe(reasons.length);
      for (const text of titles) {
        expect(text, language).not.toMatch(/firewall\.failure|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
  });

  it("names the new SSH port when the plan is out of date", () => {
    setLanguage("en");
    const text = describeFirewallFailure(failure("sshPortChanged"));
    expect(text.coded && i18n.global.t(text.key, text.params)).toContain("2222");
  });

  it("keeps the words of the firewall and any other error as they are", () => {
    expect(describeFirewallFailure(failure("rejected", "ERROR: Bad port"))).toEqual({
      coded: true, key: "firewall.failure.rejected", params: { target: "2222" }, detail: "ERROR: Bad port",
    });
    expect(describeFirewallFailure({ kind: "message", message: "timed out" })).toEqual({ coded: false, detail: "timed out" });
    expect(describeFirewallFailure({ kind: "firewallFailed", reason: "brandNew", target: "" }).coded).toBe(false);
  });
});
