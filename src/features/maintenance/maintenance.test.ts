/** Проверки правил «Обслуживания»: отсчёт по часам сервера, сроки, риски и признак новой загрузки. */
import { describe, expect, it } from "vitest";
import type { AccessForecast, CleanupSizes, PowerPlan, PowerState } from "@/shared/api/models";
import { hasCleanups, hasFreed, isDelay, isNewBoot, planOf, risksOf, secondsLeft, uniqueNames, unknownsOf } from "./maintenance";

const plan: PowerPlan = { kind: "reboot", word: "reboot", atMicros: 2_000_600_000_000, message: "" };
const state: PowerState = {
  serverTime: 2_000_000, boot: { bootId: "one", initStarted: "5" }, keepsTime: true, plan: { state: "planned", plan }, loginClosed: false,
  people: [], holders: [], work: { status: "idle" }, interrupted: false, accessUnit: "ssh.service", autostart: "yes", reboot: { state: "unknown", running: "" },
};

describe("a plan", () => {
  it("is counted down by the clock of the server", () => {
    // Часы компьютера показывают совсем другое время: важно только, сколько прошло с чтения.
    expect(secondsLeft(plan, state, 9_000_000_000, 9_000_000_000)).toBe(600);
    expect(secondsLeft(plan, state, 9_000_000_000, 9_000_090_000)).toBe(510);
    expect(secondsLeft(plan, state, 5, 700_005)).toBe(-100);
  });

  it("is not the same as nothing known", () => {
    expect(planOf(state)).toBe(plan);
    expect(planOf({ ...state, plan: { state: "nothing" } })).toBeNull();
    expect(planOf({ ...state, plan: { state: "unknown" } })).toBeNull();
  });

  it("is a whole number of minutes from ten to a day", () => {
    expect([10, 11, 1440].every(isDelay)).toBe(true);
    expect([0, 9, 1441, 10.5, Number.NaN].some(isDelay)).toBe(false);
  });
});

describe("the access after a reboot", () => {
  /** Проверка с этими ответами. */
  const forecast = (config: AccessForecast["config"], autostart: AccessForecast["autostart"]): AccessForecast => ({ config, autostart, accessUnit: "ssh.service" });

  it("is at risk only for a known reason", () => {
    expect(risksOf(forecast({ state: "invalid", detail: "line 1" }, "no"))).toEqual(["configInvalid", "autostartOff"]);
    expect(risksOf(forecast({ state: "unknown" }, "unknown"))).toEqual([]);
    expect(unknownsOf(forecast({ state: "unknown" }, "unknown"))).toEqual(["configUnknown", "autostartUnknown"]);
    expect([...risksOf(forecast({ state: "valid" }, "yes")), ...unknownsOf(forecast({ state: "valid" }, "yes"))]).toEqual([]);
  });

  it("knows a new boot by either sign", () => {
    const { boot } = state;
    expect(isNewBoot(boot, { ...boot })).toBe(false);
    expect(isNewBoot(boot, { ...boot, bootId: "two" })).toBe(true);
    // В контейнере boot_id общий с хозяином и не меняется.
    expect(isNewBoot(boot, { ...boot, initStarted: "9" })).toBe(true);
  });
});

describe("words and cleanups", () => {
  it("name everyone once", () => {
    expect(uniqueNames(["root", "ann", "", "root"])).toBe("root, ann");
  });

  it("tell an unread server from one with nothing to clean", () => {
    const nothing: CleanupSizes = { gap: null, journalBytes: null, manager: "", packagesBytes: null, containers: null, containersClosed: false, containersDetail: "" };
    expect(hasCleanups(nothing)).toBe(false);
    expect(hasCleanups({ ...nothing, journalBytes: 0 })).toBe(true);
    // Закрытый Docker — это непрочитанное, а не «чистить нечего».
    expect(hasCleanups({ ...nothing, containersClosed: true })).toBe(true);
    expect(hasCleanups({ ...nothing, gap: { reason: "needsRoot", detail: "" } })).toBe(true);
  });

  it("do not call a cleanup without a gain a success", () => {
    expect(hasFreed({ outcome: "measured", beforeBytes: 5, afterBytes: 5 })).toBe(false);
    expect(hasFreed({ outcome: "measured", beforeBytes: 5, afterBytes: 6 })).toBe(false);
    expect(hasFreed({ outcome: "measured", beforeBytes: 5, afterBytes: 4 })).toBe(true);
    expect(hasFreed({ outcome: "unknown", detail: "" })).toBeNull();
  });
});
