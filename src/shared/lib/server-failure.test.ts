/** Проверки слов об отказах списка серверов и хранилища паролей. */
import { describe, expect, it } from "vitest";
import type { CredentialReason, ServerReason } from "../api/models";
import { i18n } from "../i18n";
import { describeCredentialError, isWrongPassword } from "./credential-failure";
import { describeServerError, isServerFailure } from "./server-failure";

const serverReasons: ServerReason[] = ["empty", "badPort", "badHost", "notesTooLong", "tooLong", "badDate", "futureDate", "jumpCycle", "jumpGone", "jumpRefused", "gone", "notWritten"];
const vaultReasons: CredentialReason[] = ["tooShort", "notConfigured", "unsupported", "notRead", "notWritten", "notDeleted"];

describe("failures of the servers and of the vault", () => {
  it("name every reason in both languages and keep the words of the system apart", () => {
    for (const locale of ["ru", "en"] as const) {
      i18n.global.locale.value = locale;
      const titles = [
        ...serverReasons.map((reason) => describeServerError({ kind: "serverFailed", reason, field: null, detail: "disk full" })),
        ...vaultReasons.map((reason) => describeServerError({ kind: "credentialFailed", reason, detail: "disk full" })),
      ];
      expect(new Set(titles.map(({ title }) => title)).size).toBe(titles.length);
      for (const { title, detail } of titles) {
        expect(title).not.toMatch(/failure\./u);
        expect(detail).toBe("disk full");
      }
    }
  });

  it("know a wrong password and show an unknown error as it is", () => {
    const wrong = { kind: "masterPasswordInvalid", message: "English text of the backend" };
    expect(isWrongPassword(wrong)).toBe(true);
    expect(describeCredentialError(wrong).title).not.toContain("English");
    expect(isServerFailure({ kind: "serverFailed", reason: "melted", field: null, detail: "" })).toBe(false);
    expect(describeServerError({ kind: "message", message: "boom" })).toEqual({ title: "boom", detail: "" });
  });
});
