/** Проверки правил экрана «Обновления безопасности»: когда можно сказать «исправлений нет» и чем назван итог. */
import { beforeEach, describe, expect, it } from "vitest";
import type { AutoProblem, AutoUpdates, OutdatedProgram, SecurityState, SecurityUpdates } from "@/shared/api/models";
import { setLanguage } from "@/shared/i18n";
import { areListsOld, isSourceSilent, verdictOf } from "@/shared/lib/security-updates";
import { autoNotice, canInstall, canSwitchOn, filesText, limitTexts, orderedPrograms, supportStage } from "./security";

const day = 86_400;
const now = 1_798_200_000;

/** Состояние с этими отличиями ответа об исправлениях. */
function state(updates: Partial<SecurityUpdates> | null = {}, change: Partial<SecurityState> = {}): SecurityState {
  return {
    manager: "apt", managerName: "apt",
    updates: updates && { answer: "known", fixes: [], others: 0, listsUpdatedAt: now, sourceChangedAt: now - day, detail: "", ...updates },
    support: { release: "Debian 12", ends: null, extendedEnds: null }, autoUpdates: null, reboot: { state: "unknown", running: "" }, now, ...change,
  };
}

/** Автоматические обновления с этими помехами. */
function auto(...kinds: Exclude<AutoProblem["kind"], "timerOff">[]): AutoUpdates {
  return { installed: !kinds.includes("programMissing"), switchedOn: !kinds.includes("switchedOff"), problems: kinds.map((kind) => ({ kind })), lastRunAt: null, reboots: false, rebootTime: null, skippedSources: [], skippedPackages: [], onlyPackages: [] };
}
const fix = { name: "libssl3", from: "1", to: "2", held: false };

beforeEach(() => { setLanguage("ru"); });

describe("security verdict", () => {
  it("says that there are no fixes only with grounds", () => {
    expect(verdictOf(state())).toBe("none");
    expect(verdictOf(state({ fixes: [fix] }))).toBe("waiting");
    for (const answer of ["untold", "noLists", "noSource", "unread"] as const) expect(verdictOf(state({ answer }))).toBe(answer);
    expect(verdictOf(state(null, { manager: null, managerName: "dnf" }))).toBe("unsupported");
    expect(verdictOf(state(null, { manager: null, managerName: "" }))).toBe("noManager");
  });

  it("offers to install only what will be installed", () => {
    expect(canInstall(state({ fixes: [{ ...fix, held: true }] }))).toBe(false);
    expect(canInstall(state({ fixes: [{ ...fix, held: true }, fix] }))).toBe(true);
    expect(canInstall(state(null))).toBe(false);
  });

  it("warns about old lists by the clock of the server", () => {
    expect(areListsOld(state({ listsUpdatedAt: now - 7 * day }))).toBe(false);
    expect(areListsOld(state({ listsUpdatedAt: now - 8 * day }))).toBe(true);
    expect(areListsOld(state({ listsUpdatedAt: now - 8 * day }, { now: null }))).toBe(false);
  });

  it("does not take old lists for a source that went silent", () => {
    expect(isSourceSilent(state({ sourceChangedAt: now - 31 * day }))).toBe(true);
    expect(isSourceSilent(state({ sourceChangedAt: now - 29 * day }))).toBe(false);
    expect(isSourceSilent(state({ listsUpdatedAt: now - 90 * day, sourceChangedAt: now - 91 * day }))).toBe(false);
    expect(isSourceSilent(state({ sourceChangedAt: null }))).toBe(false);
  });

  it("tells regular support from extended and from none", () => {
    // Часы сервера стоят на 25.12.2026.
    const support = (ends: string | null, extendedEnds: string | null = null) => supportStage({ release: "", ends, extendedEnds }, now);
    expect(support("2026-12-25")).toBe("current");
    expect(support("2026-12-24", "2028-06-30")).toBe("extended");
    expect(support("2026-07-09")).toBe("over");
    expect(support("2024-08-14", "2026-08-31")).toBe("over");
    expect(support(null)).toBeNull();
    expect(supportStage({ release: "", ends: "2030-01-01", extendedEnds: null }, null)).toBeNull();
  });
});

describe("automatic updates", () => {
  it("offers to turn on only what the app can turn on", () => {
    expect(canSwitchOn(auto("switchedOff"))).toBe(true);
    expect(canSwitchOn(auto("listsOff"))).toBe(true);
    expect(canSwitchOn(auto("cronStopped"))).toBe(false);
    expect(canSwitchOn(auto("programMissing", "switchedOff"))).toBe(false);
  });

  it("tells what the program leaves out", () => {
    expect(limitTexts(auto())).toEqual([]);
    const limited = { ...auto(), skippedSources: ["noble-apps-security"], skippedPackages: ["linux-"], onlyPackages: ["^curl$"] };
    expect(limitTexts(limited)).toHaveLength(3);
    // О том, что не разрешён ни один источник, уже сказала помеха.
    expect(limitTexts({ ...limited, problems: [{ kind: "sourcesExcluded" }] })).toHaveLength(2);
  });

  it("names the outcome by what was read, not by what was written", () => {
    const read = (autoUpdates: AutoUpdates, overriddenBy: string | null = null) => ({ status: "read", autoUpdates, overriddenBy }) as const;
    expect(autoNotice(true, read(auto()))).toEqual({ failed: false, text: ["Автоматические обновления включены."] });
    expect(autoNotice(false, read(auto("switchedOff")))).toMatchObject({ failed: false });
    const overridden = autoNotice(true, read(auto("switchedOff"), "/etc/apt/apt.conf.d/99local"));
    expect(overridden.failed).toBe(true);
    expect(overridden.text[0]).toContain("/etc/apt/apt.conf.d/99local");
    const blocked = autoNotice(true, read({ ...auto(), problems: [{ kind: "timerOff", name: "apt-daily.timer" }] }));
    expect(blocked.failed).toBe(true);
    expect(blocked.text.join(" ")).toContain("apt-daily.timer");
    expect(autoNotice(false, read(auto()))).toMatchObject({ failed: true });
    expect(autoNotice(true, { status: "unknown", detail: "transport read" }).text.join(" ")).toContain("transport read");
  });
});

describe("programs with old files", () => {
  it("puts what can be restarted first", () => {
    const program = (name: string, owner: OutdatedProgram["owner"]): OutdatedProgram => ({ name, owner, processes: 1, files: [] });
    const service = (name: string) => ({ kind: "service", unit: { name, user: false } }) as const;
    const programs = [program("systemd", { kind: "system" }), program("nginx", service("nginx.service")), program("bash", { kind: "session" }), program("cron", service("cron.service"))];
    expect(orderedPrograms({ complete: true, gap: null, programs }).map(({ name }) => name)).toEqual(["cron", "nginx", "bash", "systemd"]);
  });

  it("names a few files and counts the rest", () => {
    const files = (count: number) => filesText({ name: "a", owner: { kind: "other" }, processes: 1, files: Array.from({ length: count }, (_, index) => `/${String(index)}`) });
    expect(files(3)).toBe("/0, /1, /2");
    expect(files(5)).toBe("/0, /1, /2 и ещё 2");
  });
});
