/** Проверки слов о файле со списком серверов. */
import { describe, expect, it, vi } from "vitest";
import type { ServerField, ServerListReason, ServerReason } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import { describeServerListError, isListRefusal } from "@/shared/lib/server-list-failure";
import { listFileName, refusalOf } from "./list-file";

vi.mock("@/shared/api/servers", () => ({}));

const reasons = { tooShort: 0, notList: 0, tooNew: 0, tooLarge: 0, damaged: 0, notOpened: 0, changed: 0, notRead: 0, notWritten: 0 } satisfies Record<ServerListReason, 0>;
const problems: readonly (readonly [ServerReason, ServerField | null])[] = [["empty", "keyPath"], ["tooLong", "caution"], ["badPort", "port"], ["badHost", "host"], ["notesTooLong", "notes"], ["badDate", "backupCheckedOn"], ["futureDate", "backupCheckedOn"], ["jumpCycle", "jumpHost"], ["jumpGone", "jumpHost"], ["jumpRefused", "jumpHost"], ["gone", null], ["notWritten", null]];

describe("the file with the server list", () => {
  it("names every refusal in both languages and keeps the words of the system apart", () => {
    for (const locale of ["ru", "en"] as const) {
      i18n.global.locale.value = locale;
      const titles = Object.keys(reasons).map((reason) => describeServerListError({ kind: "serverListFailed", reason, detail: "disk full" }));
      expect(new Set(titles.map(({ title }) => title)).size).toBe(titles.length);
      for (const { title, detail } of titles) expect([title.includes("failure."), detail]).toEqual([false, "disk full"]);
    }
    expect(describeServerListError({ kind: "message", message: "boom" }).title).toBe("boom");
    expect(isListRefusal({ kind: "serverListFailed", reason: "changed", detail: "" }, "changed")).toBe(true);
  });

  it("says why a server cannot be imported, and which field is wrong", () => {
    for (const locale of ["ru", "en"] as const) {
      i18n.global.locale.value = locale;
      const words = problems.map(([reason, field]) => refusalOf({ name: "", host: "", port: 0, username: "", reason, field }));
      for (const text of words) expect(text).not.toMatch(/servers\.|\{/u);
      expect(new Set(words).size).toBe(words.length - 1);
    }
    expect(refusalOf({ name: "", host: "", port: 0, username: "", reason: "empty", field: "keyPath" })).toBe("not filled in: Private key file");
  });

  it("is called by the day of the export", () => {
    expect(listFileName(new Date(2026, 11, 8))).toBe("servmgrbox-servers-2026-12-08.servmgrbox");
  });
});
