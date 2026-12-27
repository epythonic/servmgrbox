/** Проверки поиска в палитре. */
import { describe, expect, it } from "vitest";
import type { ServerCapabilities, ServerProfile } from "@/shared/api/models";
import { findIn, indexServer } from "@/features/inventory/search";
import { searchPalette, type PaletteEntry } from "./palette";

/** Сервер с именем и адресом; остальное для поиска не важно. */
function server(id: string, name: string, tags: string[] = []): ServerProfile {
  return { id, name, host: `${id}.example.net`, username: "root", port: 22, authMethod: "password", tags, notes: "", card: { responsible: "", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }, favorite: false, createdAt: "", updatedAt: "" };
}

const web = server("s1", "web-1", ["nginx"]);
const db = server("s2", "db-1");
const bare: ServerCapabilities = { distro: "Alpine Linux v3.21", initSystem: null, systemd: false, docker: false, podman: false, sudo: true, journalctl: false, logread: true, cron: true, architecture: "x86_64", coreutilsVariant: "busybox", root: true, packageManager: "apk" };

/** Поиск по тому, что известно без описи. */
const find = (item: ServerProfile, query: string) => findIn(indexServer(item, []), query);

/** Ключи найденных строк. */
function keys(query: string, current: ServerProfile | null = web, capabilities: ServerCapabilities | null = null): string[] {
  return searchPalette(query, { servers: [web, db], current, capabilities, find }).flatMap((group) => group.entries.map((entry: PaletteEntry) => entry.key));
}

describe("palette", () => {
  it("finds a section in both languages and in the wrong layout", () => {
    for (const query of ["служ", "cke;", "servic", "systemctl"]) expect(keys(query), query).toContain("section:services");
  });

  it("finds a server by name, address and tag", () => {
    expect(keys("web")).toContain("server:s1");
    expect(keys("s2.example")).toEqual(["server:s2"]);
    expect(keys("nginx")).toEqual(["server:s1"]);
  });

  it("tells what matched when the name did not", () => {
    const noted = { ...db, notes: "billing" };
    const [entry] = searchPalette("billing", { servers: [web, noted], current: web, capabilities: null, find }).flatMap((group) => group.entries);
    expect(entry).toMatchObject({ kind: "server", server: { id: "s2" }, hits: [{ kind: "notes", text: "billing", readAt: null }] });
    expect(searchPalette("db-1", { servers: [noted], current: web, capabilities: null, find })[0]?.entries[0]).toMatchObject({ hits: [] });
  });

  it("offers the other servers and all sections before typing", () => {
    expect(keys("")).not.toContain("server:s1");
    expect(keys("")).toEqual(expect.arrayContaining(["server:s2", "section:overview", "app:settings"]));
  });

  it("offers no sections without a server", () => {
    expect(keys("", null).some((key) => key.startsWith("section:"))).toBe(false);
  });

  it("offers the help with and without a server", () => {
    for (const query of ["справ", "help"]) expect(keys(query, null), query).toContain("app:help");
  });

  it("says what a section lacks", () => {
    const entries = searchPalette("docker", { servers: [], current: web, capabilities: bare, find }).flatMap((group) => group.entries);
    expect(entries.length).toBe(5);
    expect(entries.every((entry) => entry.kind === "section" && entry.missing === "containers")).toBe(true);
  });

  it("returns nothing for nonsense", () => {
    expect(keys("qqqqqq")).toEqual([]);
  });
});
