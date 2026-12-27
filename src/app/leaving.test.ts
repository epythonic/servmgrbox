/** Проверки вопроса перед закрытием приложения: когда он нужен и что в нём сказано. */
import { beforeAll, describe, expect, it } from "vitest";
import { i18n } from "@/shared/i18n";
import { closingQuestion, type OpenWork } from "./leaving";

/** Приложение, в котором не открыто ничего, кроме названного. */
function open(change: Partial<OpenWork> = {}): OpenWork {
  return { unsaved: false, running: [], queued: [], programs: [], tunnels: [], sweeping: false, connected: [], ...change };
}

beforeAll(() => { i18n.global.locale.value = "en"; });

describe("the question before the app closes", () => {
  it("is not asked when nothing is open", () => {
    expect(closingQuestion(open(), false)).toEqual([]);
    expect(closingQuestion(open(), true)).toEqual([]);
  });

  it("names the connected servers, and does not hold the end of the session for them", () => {
    const connected = open({ connected: ["web", "db"] });
    expect(closingQuestion(connected, false)).toEqual(["The connections to these servers will close: web, db."]);
    expect(closingQuestion(connected, true)).toEqual([]);
    expect(closingQuestion(open({ connected: ["web"] }), false)).toEqual(["The connection to web will close."]);
  });

  it("speaks of a running update of the inventory only to the user", () => {
    expect(closingQuestion(open({ sweeping: true }), false)).toHaveLength(1);
    expect(closingQuestion(open({ sweeping: true }), true)).toEqual([]);
  });

  it.each([
    ["a tunnel", { tunnels: ["db (web)"] }, "db (web)"],
    ["a program", { programs: ["vim (web) will stop."] }, "vim (web)"],
    ["an action", { running: ["Upload · a.tar (web)"] }, "Upload · a.tar (web)"],
    ["what waits for its turn", { queued: ["Upload · b.tar (web)"] }, "will not start: Upload · b.tar (web)"],
    ["typed text", { unsaved: true }, "not saved"],
  ] as const)("names %s even when the system ends the app", (_, change, words) => {
    for (const bySystem of [false, true]) expect(closingQuestion(open(change), bySystem).join(" ")).toContain(words);
  });

  it("puts what will be lost before what will only close", () => {
    const text = closingQuestion({ unsaved: true, running: ["Upload"], queued: ["Restart"], programs: ["vim"], tunnels: ["db"], sweeping: true, connected: ["web"] }, true);
    const places = ["not saved", "Upload", "Restart", "vim", "db", "inventory", "web"].map((word) => text.findIndex((line) => line.includes(word)));
    expect(places).toEqual([0, 1, 2, 3, 4, 5, 6]);
  });

  it("names five servers and counts the rest", () => {
    const names = Array.from({ length: 12 }, (_, index) => `s${index + 1}`);
    expect(closingQuestion(open({ connected: names }), false)).toEqual(["The connections to these servers will close: s1, s2, s3, s4, s5 and 7 more."]);
    expect(closingQuestion(open({ connected: names.slice(0, 5) }), false)[0]).not.toContain("more");
  });
});
