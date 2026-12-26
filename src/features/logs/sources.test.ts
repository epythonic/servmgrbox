/** Проверки источников журнала: имя, сравнение, просьбы разделов и то, чего нет на сервере. */
import { describe, expect, it } from "vitest";
import type { ServerCapabilities } from "@/shared/api/models";
import { filterChoices, meantChoice } from "./choices";
import { knowsPeriod, missingFor, sameSource, sourceKinds, sourceName, sourceOf } from "./sources";

/** Сервер, на котором есть только названное. */
function server(change: Partial<ServerCapabilities>): ServerCapabilities {
  return { distro: null, packageManager: null, initSystem: null, systemd: false, docker: false, podman: false, sudo: false, journalctl: false, logread: false, cron: false, architecture: null, coreutilsVariant: "GNU", root: false, ...change };
}

describe("log sources", () => {
  it("are named by what they show", () => {
    expect(sourceName({ kind: "compose", project: "shop", service: null })).toBe("shop");
    expect(sourceName({ kind: "compose", project: "shop", service: "web" })).toBe("shop / web");
    expect(sourceName({ kind: "file", path: "/a.log", container: "web" })).toBe("web:/a.log");
    // Контейнер и служба с одним именем — разные журналы.
    expect(sameSource({ kind: "container", name: "web" }, { kind: "service", name: "web" })).toBe(false);
    expect(sameSource({ kind: "container", name: "web" }, { kind: "container", name: "web" })).toBe(true);
  });

  it("come from the wishes of other sections", () => {
    expect(sourceOf({ kind: "logs", container: "web" })).toEqual({ kind: "container", name: "web" });
    expect(sourceOf({ kind: "composeLogs", project: "shop" })).toEqual({ kind: "compose", project: "shop", service: null });
    expect(sourceOf({ kind: "serviceLogs", service: "ssh.service" })).toEqual({ kind: "service", name: "ssh.service" });
    expect(sourceOf({ kind: "services", query: "ssh" })).toBeNull();
  });

  it("that the server lacks are told", () => {
    const missing = (capabilities: ServerCapabilities | null) => sourceKinds.map((kind) => missingFor(kind, capabilities));
    expect(missing(null)).toEqual([null, null, null, null, null]);
    expect(missing(server({}))).toEqual([null, "journal", "containers", "containers", null]);
    expect(missing(server({ systemd: true, journalctl: true, podman: true }))).toEqual([null, null, null, null, null]);
    expect([knowsPeriod({ kind: "journal" }), knowsPeriod({ kind: "program" }), knowsPeriod({ kind: "buffer" }), knowsPeriod({ kind: "file", path: "/a" })]).toEqual([true, true, false, false]);
  });

  it("are found by the name and by the explanation", () => {
    const items = [
      { source: { kind: "service", name: "ssh.service" }, detail: "OpenBSD Secure Shell", closed: false },
      { source: { kind: "service", name: "cron.service" }, detail: "", closed: false },
    ] as const;
    expect(filterChoices(items, "SHELL").map(({ source }) => sourceName(source))).toEqual(["ssh.service"]);
    expect(filterChoices(items, " ")).toHaveLength(2);
  });

  it("are meant by a whole name even when others contain it", () => {
    const items = (["web", "web-2"] as const).map((name) => ({ source: { kind: "container", name }, detail: "", closed: false }) as const);
    const name = (query: string) => { const choice = meantChoice(filterChoices(items, query), query); return choice && sourceName(choice.source); };
    expect([name("web"), name("web-"), name("we"), name("db")]).toEqual(["web", "web-2", null, null]);
    const units = (["ssh.service", "sshd-keygen.service"] as const).map((unit) => ({ source: { kind: "service", name: unit }, detail: "", closed: false }) as const);
    expect(meantChoice(units, "ssh")).toBe(units[0]);
  });
});
