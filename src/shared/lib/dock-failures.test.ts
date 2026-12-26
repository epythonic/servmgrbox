/** Проверки отказов терминала и журнала: у каждой причины есть слова, а чужая ошибка причиной не становится. */
import { describe, expect, it } from "vitest";
import { dictionaries } from "../i18n";
import { describeLogFailure } from "./log-failure";
import { describeTerminalFailure } from "./terminal-failure";

describe("failures of the panel", () => {
  it("are named in both languages", () => {
    for (const messages of Object.values(dictionaries)) {
      for (const reason of Object.keys(messages.logs.failure)) {
        expect(describeLogFailure({ kind: "logFailed", reason, detail: "words" })).toEqual({ coded: true, key: `logs.failure.${reason}`, detail: "words" });
      }
      for (const reason of Object.keys(messages.terminal.failure)) {
        expect(describeTerminalFailure({ kind: "terminalFailed", reason, detail: "" })).toEqual({ coded: true, key: `terminal.failure.${reason}`, detail: "" });
      }
    }
  });

  it("do not take another error for their own", () => {
    expect(describeLogFailure({ kind: "terminalFailed", reason: "refused", message: "no" })).toEqual({ coded: false, detail: "no" });
    expect(describeTerminalFailure({ kind: "terminalFailed", reason: "strange", message: "no" })).toEqual({ coded: false, detail: "no" });
  });
});
