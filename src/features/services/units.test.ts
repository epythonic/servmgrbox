/** Проверки правил экрана «Службы»: порядок, поиск, отбор, счётчики и применимые действия. */
import { describe, expect, it } from "vitest";
import type { ServiceUnit } from "@/shared/api/models";
import { actionsFor, countUnits, visibleUnits } from "./units";

/** Работающая служба с включённым автозапуском, изменённая по `change`. */
function unit(name: string, change: Partial<ServiceUnit> = {}): ServiceUnit {
  return { name: `${name}.service`, description: null, load: "loaded", active: "active", sub: "running", autostart: "enabled", autostartRaw: null, guardsAccess: false, ...change };
}

const units = [
  unit("alpha", { description: "Web server" }),
  unit("beta", { active: "inactive" }),
  unit("gamma", { active: "failed", description: "Sends mail" }),
  unit("delta", { active: "activating" }),
  unit("web"),
];
const names = (list: ServiceUnit[]): string => list.map((item) => item.name.replace(".service", "")).join(" ");

describe("service units", () => {
  it("puts the failed ones first whatever is searched or filtered", () => {
    expect(names(visibleUnits(units, "", "all"))).toBe("gamma alpha beta delta web");
    expect(names(visibleUnits(units, "a", "all"))).toBe("gamma alpha beta delta");
  });

  it("searches the name and the description in any case", () => {
    expect(names(visibleUnits(units, "WEB", "all"))).toBe("alpha web");
    expect(names(visibleUnits(units, " mail ", "all"))).toBe("gamma");
    expect(visibleUnits(units, "nothing", "all")).toEqual([]);
  });

  it("filters by the state and counts every service", () => {
    expect(names(visibleUnits(units, "", "running"))).toBe("alpha delta web");
    expect(names(visibleUnits(units, "", "stopped"))).toBe("beta");
    expect(names(visibleUnits(units, "web", "failed"))).toBe("");
    expect(countUnits(units)).toEqual({ all: 5, failed: 1, running: 3, stopped: 1 });
  });

  it("offers only what can succeed and would change something", () => {
    expect(actionsFor(unit("a"), true)).toEqual(["stop", "restart", "reload", "disable"]);
    expect(actionsFor(unit("a", { active: "inactive", autostart: "disabled" }), true)).toEqual(["start", "enable"]);
    expect(actionsFor(unit("a", { active: "failed" }), null)).toEqual(["start", "disable"]);
    expect(actionsFor(unit("a", { autostart: "runtime" }), false)).toEqual(["stop", "restart", "enable", "disable"]);
  });

  it("does not offer to reload before it is known that the service can", () => {
    expect(actionsFor(unit("a"), null)).not.toContain("reload");
    expect(actionsFor(unit("a"), false)).not.toContain("reload");
    expect(actionsFor(unit("a", { active: "activating" }), true)).not.toContain("reload");
  });

  it("leaves the autostart alone where it cannot be changed", () => {
    for (const autostart of ["unmanaged", "other", null] as const) {
      expect(actionsFor(unit("a", { autostart }), false), String(autostart)).toEqual(["stop", "restart"]);
    }
  });

  it("does not offer to start what cannot start", () => {
    expect(actionsFor(unit("a", { load: "masked", active: "inactive", autostart: "masked" }), false)).toEqual([]);
    expect(actionsFor(unit("a", { load: "masked", autostart: "masked" }), true)).toEqual(["stop"]);
    expect(actionsFor(unit("a", { load: "notFound", active: "failed", autostart: null }), false)).toEqual([]);
  });
});
