/** Проверки слов о туннелях, поиска и заготовки формы. */
import { beforeEach, describe, expect, it } from "vitest";
import type { TunnelConfig, TunnelKind } from "@/shared/api/models";
import { i18n, setLanguage } from "@/shared/i18n";
import { addressToUse, draftOf, inputOf, isLoopback, newDraft, portNumber, refusalText, routeOf, samePort, visibleTunnels } from "./tunnels";

/** Сохранённый туннель. */
function tunnel(id: string, change: Partial<TunnelConfig> = {}): TunnelConfig {
  return { id, serverId: "a", name: id, kind: "local", bindHost: "localhost", bindPort: 5432, targetHost: "db.internal", targetPort: 5432, ...change };
}

beforeEach(() => { setLanguage("en"); });

describe("addresses", () => {
  it("shows where a tunnel leads", () => {
    expect(routeOf(tunnel("db"))).toBe("localhost:5432 → db.internal:5432");
    expect(routeOf(tunnel("db", { bindHost: "::1", targetHost: "fd00::5" }))).toBe("[::1]:5432 → [fd00::5]:5432");
    expect(routeOf(tunnel("proxy", { kind: "socks", bindPort: 1080, targetHost: "", targetPort: 0 }))).toBe("localhost:1080 → wherever the program asks");
  });

  it("gives the programs an address they can connect to", () => {
    expect(addressToUse(tunnel("db"))).toBe("localhost:5432");
    expect(addressToUse(tunnel("db", { bindHost: "0.0.0.0" }))).toBe("127.0.0.1:5432");
    expect(addressToUse(tunnel("db", { bindHost: "::" }))).toBe("[::1]:5432");
    expect(addressToUse(tunnel("db", { bindHost: "192.168.1.5" }))).toBe("192.168.1.5:5432");
    expect(addressToUse(tunnel("proxy", { kind: "socks", bindHost: "::1", bindPort: 1080 }))).toBe("socks5h://[::1]:1080");
    expect(addressToUse(tunnel("back", { kind: "remote" }))).toBeNull();
  });

  it("knows which addresses only this side can use", () => {
    for (const host of ["localhost", " LOCALHOST ", "127.0.0.1", "127.8.9.1", "::1", "[::1]"]) expect(isLoopback(host), host).toBe(true);
    for (const host of ["0.0.0.0", "::", "", "192.168.1.5", "127.example.com", "localhost.example.com"]) expect(isLoopback(host), host).toBe(false);
  });

  it("names every reason a connection was refused and its target", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = (["forbidden", "unreachable", "silent", "local"] as const).map((reason) => refusalText({ at: 0, target: "db:5432", reason, detail: "" }));
      expect(new Set(texts).size).toBe(4);
      for (const text of texts) {
        expect(text).toContain("db:5432");
        expect(text).not.toMatch(/tunnels\.refusal|[{}]/u);
      }
    }
  });
});

describe("list", () => {
  it("finds a tunnel by its name, address, port and kind", () => {
    const all = [tunnel("Base"), tunnel("Proxy", { kind: "socks", bindPort: 1080 }), tunnel("Web", { kind: "remote", bindPort: 8080, targetHost: "localhost", targetPort: 3000 })];
    const names = (query: string): string => visibleTunnels(all, query).map(({ name }) => name).join();
    expect(names("")).toBe("Base,Proxy,Web");
    expect(names(" base ")).toBe("Base");
    expect(names(":3000")).toBe("Web");
    expect(names("DB.INTERNAL")).toBe("Base");
    expect(names("socks")).toBe("Proxy");
    expect(names("zzz")).toBe("");
  });

  it("finds a neighbour on the same port of the same side", () => {
    const all = [tunnel("a", { bindPort: 1080 }), tunnel("b", { kind: "remote", bindPort: 8080 })];
    expect(samePort(all, null, "socks", 1080)?.id).toBe("a");
    expect(samePort(all, "a", "local", 1080)).toBeNull();
    // Порт сервера и порт этого компьютера друг другу не мешают.
    expect(samePort(all, null, "remote", 1080)).toBeNull();
    expect(samePort(all, null, "local", 8080)).toBeNull();
    expect(samePort(all, null, "remote", 8080)?.id).toBe("b");
  });
});

describe("form", () => {
  it("starts empty and accepts only on this computer", () => {
    expect(newDraft([], null)).toMatchObject({ id: null, kind: "local", name: "", bindHost: "localhost", bindPort: "", targetHost: "", targetPort: "" });
  });

  it("offers a free port for a target named by another section", () => {
    expect(newDraft([], { host: "127.0.0.1", port: 5432 })).toMatchObject({ name: "Port 5432", bindPort: "5432", targetHost: "127.0.0.1", targetPort: "5432" });
    expect(newDraft([], { host: "::1", port: 80 }).bindPort).toBe("8080");
    expect(newDraft([tunnel("a")], { host: "127.0.0.1", port: 5432 }).bindPort).toBe("13432");
    expect(newDraft([tunnel("a", { bindPort: 60_000 })], { host: "127.0.0.1", port: 60_000 }).bindPort).toBe("");
  });

  it("returns a saved tunnel unchanged", () => {
    for (const kind of ["local", "remote"] satisfies TunnelKind[]) expect(inputOf("a", draftOf(tunnel("db", { kind })))).toEqual(tunnel("db", { kind }));
    expect(draftOf(tunnel("p", { kind: "socks", targetHost: "", targetPort: 0 })).targetPort).toBe("");
  });

  it("does not turn a text into a port", () => {
    expect(portNumber(" 8080 ")).toBe(8080);
    for (const text of ["", "80a", "-1", "1e3", "8 0", "123456", "80.5"]) expect(portNumber(text), text).toBe(0);
  });

  it("explains every kind in both languages", () => {
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      for (const kind of ["local", "socks", "remote"] as const) expect(i18n.global.t(`tunnels.kinds.${kind}.hint`)).not.toContain("tunnels.");
    }
  });
});
