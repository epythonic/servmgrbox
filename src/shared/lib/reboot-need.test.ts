/** Проверки слов о перезагрузке: у каждого ответа сервера свой текст, а пакеты названы. */
import { describe, expect, it } from "vitest";
import type { RebootNeed } from "../api/models";
import { i18n, setLanguage } from "../i18n";
import { rebootText } from "./reboot-need";

const running = "6.1.0-9-amd64";
const answers: RebootNeed[] = [
  { state: "needed", running, reason: { kind: "flag", packages: ["libc6"] } },
  { state: "needed", running, reason: { kind: "flag", packages: [] } },
  { state: "needed", running, reason: { kind: "newerKernel", installed: "6.1.0-59-amd64" } },
  { state: "needed", running, reason: { kind: "kernelRemoved" } },
  { state: "needed", running, reason: { kind: "tool" } },
  { state: "notNeeded", running },
  { state: "unknown", running },
];

describe("reboot need", () => {
  it("has its own words for every answer in both languages", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = answers.map((answer) => {
        const { key, params } = rebootText(answer);
        return i18n.global.t(`rebootNeed.${key}`, params);
      });
      expect(new Set(texts).size).toBe(answers.length);
      for (const text of texts) expect(text).not.toMatch(/rebootNeed|[{}]/u);
      expect(texts[0]).toContain("libc6");
      expect(texts[2]).toContain("6.1.0-59-amd64");
    }
  });

  it("does not list dozens of packages", () => {
    const packages = Array.from({ length: 30 }, (_, index) => `p${String(index)}`);
    expect(rebootText({ state: "needed", running, reason: { kind: "flag", packages } }).params.packages).toBe("p0, p1, p2, p3, p4…");
  });
});
