/** Проверки правил экрана «Пакеты»: списки, доступные изменения, опасный план и слова об исходе. */
import { beforeEach, describe, expect, it } from "vitest";
import type { Package, PackageChange, PackageOutcome, PackagePlan, PackageState, PlannedPackage } from "@/shared/api/models";
import { setLanguage } from "@/shared/i18n";
import { changesOf, countUpgrades, isEmpty, isRisky, listNames, outcomeNotice, partsOf, rowNamed, rowsOf, unasked } from "./packages";

/** Установленный пакет. */
function item(name: string, change: Partial<Package> = {}): Package {
  return { name, version: "1.0", architecture: "all", description: `About ${name}`, held: false, upgrade: null, ...change };
}

/** Состояние с этими пакетами. */
function state(packages: Package[], change: Partial<PackageState> = {}): PackageState {
  return { manager: "apt", packages, upgradesKnown: true, detail: "", listsUpdatedAt: 1, work: { status: "idle" }, unfinished: [], interrupted: false, reboot: { state: "unknown", running: "" }, ...change };
}

/** Пакет плана. */
function planned(name: string, from: string | null = "1.0", to: string | null = "2.0"): PlannedPackage {
  return { name, from, to, security: null };
}

/** План с этими изменениями. */
function plan(change: Partial<PackagePlan> = {}): PackagePlan {
  return { installs: [], upgrades: [], removals: [], staying: [], approximate: false, accessUnknown: false, downloadBytes: null, lines: ["line"], ...change };
}

const upgrade = { version: "2.0", security: false };
const urgent = { version: "2.0", security: true };
const server = state([item("bash"), item("curl", { upgrade }), item("openssl", { upgrade: urgent }), item("nginx", { upgrade, held: true })], { unfinished: ["bash"] });

beforeEach(() => { setLanguage("ru"); });

describe("lists of packages", () => {
  it("put security updates first and keep the rest in order", () => {
    expect(rowsOf(server, "upgrades", "", null).map(({ name }) => name)).toEqual(["openssl", "curl", "nginx"]);
    expect(countUpgrades(server)).toEqual({ all: 3, security: 1 });
  });

  it("search in names and descriptions by every word", () => {
    const names = (query: string): string[] => rowsOf(server, "installed", query, null).map(({ name }) => name);
    expect(names("")).toHaveLength(4);
    expect(names(" ABOUT cur ")).toEqual(["curl"]);
    expect(names("nothing")).toEqual([]);
  });

  it("show what the repositories answered and mark what is installed", () => {
    const found = { packages: [{ name: "curl", description: "found" }, { name: "jq", description: "json" }], more: false };
    const rows = rowsOf(server, "repositories", "ignored", found);
    expect(rows.map(({ name, installed }) => [name, installed?.version ?? null])).toEqual([["curl", "1.0"], ["jq", null]]);
    expect(rowsOf(server, "repositories", "jq", null)).toEqual([]);
    expect(rowNamed(server, "jq", found)?.description).toBe("json");
    expect(rowNamed(server, "bash", null)?.unfinished).toBe(true);
    expect(rowNamed(server, "gone", found)).toBeNull();
  });
});

describe("changes of a package", () => {
  it("depend on what is installed and held", () => {
    const kinds = (name: string): string[] => {
      const row = rowNamed(server, name, { packages: [{ name: "jq", description: "" }], more: false });
      return row ? changesOf(row).map(({ kind }) => kind) : [];
    };
    expect(kinds("curl")).toEqual(["upgrade", "remove"]);
    expect(kinds("nginx")).toEqual(["remove"]);
    expect(kinds("bash")).toEqual(["remove"]);
    expect(kinds("jq")).toEqual(["install"]);
  });

  it("are risky when someone unnamed goes or the access is unknown", () => {
    const removal: PackageChange = { kind: "remove", name: "lib" };
    const alone = plan({ removals: [planned("lib", "1.0", null)] });
    const crowd = plan({ removals: [planned("app", "1.0", null), planned("lib", "1.0", null)] });
    expect([isRisky(removal, alone), isRisky(removal, crowd)]).toEqual([false, true]);
    expect(isRisky(removal, { ...alone, accessUnknown: true })).toBe(true);
    // Установка, которая вытесняет пакет, опасна сама по себе.
    expect(unasked({ kind: "install", name: "foe" }, crowd)).toHaveLength(2);
  });

  it("have nothing to do when the plan is empty, unless the work is being finished", () => {
    expect(isEmpty({ kind: "upgradeAll" }, plan({ lines: [] }))).toBe(true);
    expect(isEmpty({ kind: "finish" }, plan({ lines: [] }))).toBe(false);
  });
});

describe("outcome", () => {
  const removal: PackageChange = { kind: "remove", name: "lib" };
  const removed = plan({ removals: [planned("app", "1.0", null), planned("lib", "1.0", null)] });
  const all: PackageChange = { kind: "upgradeAll" };
  const updated = plan({ upgrades: [planned("curl"), planned("openssl")] });

  it("is told in words of both languages", () => {
    const outcomes: PackageOutcome[] = [
      { status: "done", newSettings: ["/etc/a.dpkg-dist"] }, { status: "partly", remaining: ["curl"], detail: "", newSettings: null },
      { status: "partly", remaining: [], detail: "", newSettings: [] }, { status: "continues" }, { status: "unknown", detail: "" },
    ];
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      for (const change of [all, removal, { kind: "install", name: "x" }, { kind: "upgrade", name: "x" }, { kind: "finish" }] satisfies PackageChange[]) {
        const texts = outcomes.map((outcome) => outcomeNotice(change, updated, outcome, "apt").text.join(" "));
        expect(new Set(texts).size).toBe(outcomes.length);
        for (const text of texts) {
          expect(text).not.toMatch(/packages\.|[{}]/u);
          expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
        }
      }
    }
  });

  it("names those who went along and the new settings", () => {
    expect(outcomeNotice(removal, removed, { status: "done", newSettings: [] }, "apt")).toEqual({ failed: false, text: ["Пакет lib удалён.", "Вместе с ним удалены: app."] });
    expect(outcomeNotice(all, updated, { status: "done", newSettings: ["/etc/a.dpkg-dist"] }, "apt").text).toEqual(["Обновлены 2 пакета.", "Ваши настройки сохранены. Новые версии лежат рядом: /etc/a.dpkg-dist."]);
    // Ответ потерян: о настройках сказать нечего, но только если что-то обновлялось.
    expect(outcomeNotice(all, updated, { status: "done", newSettings: null }, "apt").text).toHaveLength(2);
    expect(outcomeNotice(removal, removed, { status: "done", newSettings: null }, "apt").text).toHaveLength(2);
  });

  it("does not promise what apk skips when it installs a package again", () => {
    const again = plan({ upgrades: [planned("nginx", "1.0", "1.0")] });
    const text = (manager: "apt" | "apk", what = again): string => outcomeNotice({ kind: "finish" }, what, { status: "done", newSettings: [] }, manager).text.join(" ");
    expect(text("apk")).toContain("nginx");
    expect(text("apk")).toContain("не повторяет");
    // APT сценарий повторяет, а без переустановки говорить не о чем.
    for (const other of [text("apt"), text("apk", updated)]) expect(other).toBe("Прошлая установка доведена до конца.");
  });

  it("shows a package installed again apart from the updates", () => {
    const parts = partsOf(plan({ installs: [], upgrades: [planned("curl"), planned("nginx", "1.0", "1.0")], removals: [planned("lib", "1.0", null)] }));
    expect(parts.map(({ kind, packages }) => `${kind} ${packages.map(({ name }) => name).join()}`)).toEqual(["removals lib", "upgrades curl", "reinstalls nginx"]);
  });

  it("keeps the words of the server when not everything is done", () => {
    const notice = outcomeNotice(all, updated, { status: "partly", remaining: ["curl"], detail: "E: no", newSettings: [] }, "apt");
    expect(notice.failed).toBe(true);
    expect(notice.text).toEqual(["Обновление пакетов: сделано не всё. Осталось: curl.", "Сообщение сервера: E: no"]);
  });

  it("cuts a long list of names and says how many are left", () => {
    const names = Array.from({ length: 15 }, (_, index) => `p${String(index)}`);
    expect(listNames(names)).toMatch(/p11 и ещё 3$/u);
    expect(listNames(["a", "b"])).toBe("a, b");
  });
});
