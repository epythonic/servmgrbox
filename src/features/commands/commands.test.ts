/** Проверки слов об исходе, поиска и полей формы. */
import { beforeEach, describe, expect, it } from "vitest";
import type { CommandOutcome, SavedCommand } from "@/shared/api/models";
import { setLanguage } from "@/shared/i18n";
import { callsSudo, draftOf, inputOf, judge, newDraft, outcomeLines, visibleCommands } from "./commands";

/** Сохранённая команда. */
function command(id: string, text: string, change: Partial<SavedCommand> = {}): SavedCommand {
  return { id, serverId: "a", name: id, command: text, asRoot: false, ask: false, ...change };
}

/** Команда закончилась сама. */
function finished(exitCode: number, background = 0): CommandOutcome {
  return { status: "finished", exitCode, background };
}

beforeEach(() => { setLanguage("ru"); });

describe("outcome", () => {
  it("is told in words for every case and language", () => {
    const outcomes: CommandOutcome[] = [finished(0), finished(3), finished(127), finished(126), finished(137), { status: "stopped", remains: false }, { status: "stopped", remains: true }, { status: "unknown" }];
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = outcomes.map((outcome) => outcomeLines(outcome).join(" "));
      expect(new Set(texts).size).toBe(outcomes.length);
      for (const text of texts) expect(text).not.toMatch(/commands\.|[{}]/u);
    }
  });

  it("explains a code only when there is something to say", () => {
    expect(outcomeLines(finished(3))).toEqual(["Закончилась с кодом 3."]);
    expect(outcomeLines(finished(137))[1]).toContain("KILL");
    expect(outcomeLines(finished(162))[1]).toContain("34");
    expect(outcomeLines(finished(255))).toHaveLength(1);
  });

  it("counts the processes left behind", () => {
    expect(outcomeLines(finished(0, 1))[1]).toBe("В фоне работает ещё 1 процесс.");
    expect(outcomeLines(finished(0, 5))[1]).toBe("В фоне работают ещё 5 процессов.");
  });

  it("is a failure in the list of operations unless the code is zero", () => {
    expect(judge(finished(0, 2))).toBeNull();
    expect(judge(finished(3))).toEqual({ outcome: "failed", message: "Закончилась с кодом 3." });
    expect(judge({ status: "stopped", remains: false })?.outcome).toBe("interrupted");
    expect(judge({ status: "unknown" })?.outcome).toBe("interrupted");
  });
});

describe("list and form", () => {
  it("finds a command by its name and text", () => {
    const all = [command("Disk", "df -h"), command("Web", "systemctl status nginx")];
    const names = (query: string): string => visibleCommands(all, query).map(({ name }) => name).join();
    expect(names("")).toBe("Disk,Web");
    expect(names(" NGINX ")).toBe("Web");
    expect(names("disk")).toBe("Disk");
    expect(names("zzz")).toBe("");
  });

  it("keeps the owner and the marks of a command", () => {
    expect(inputOf("a", newDraft)).toEqual({ id: null, serverId: "a", name: "", command: "", asRoot: false, ask: false });
    const shared = command("c", "df", { serverId: null, asRoot: true, ask: true });
    expect(inputOf("b", draftOf(shared))).toEqual(shared);
    expect(inputOf("a", draftOf(command("c", "df")))).toEqual(command("c", "df"));
  });

  it("notices sudo in the text", () => {
    for (const text of ["sudo id", "cd /; sudo id", "a && sudo -n b", "x\nsudo y", "$(sudo id)"]) expect(callsSudo(text), text).toBe(true);
    for (const text of ["pseudo id", "echo sudo", "cat /etc/sudoers", "visudo -c"]) expect(callsSudo(text), text).toBe(false);
  });
});
