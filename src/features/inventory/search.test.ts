/** Проверки поиска по карточке, заметкам и описи: сценарии требования «Поиск по описи». */
import { describe, expect, it } from "vitest";
import type { InventoryContent, InventoryPort, InventoryRecord, ServerProfile } from "@/shared/api/models";
import { findIn, indexServer, isWhole, partsForRoot } from "./search";

/** Сервер `web-1` группы `acme`. */
function server(change: Partial<ServerProfile> = {}): ServerProfile {
  return { id: "s1", name: "web-1", host: "203.0.113.7", username: "root", port: 22, authMethod: "password", groupName: "acme", tags: ["prod"], notes: "", card: { responsible: "", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }, favorite: false, createdAt: "", updatedAt: "", ...change };
}

/** Прочитанная часть описи. */
function record(content: InventoryContent, change: Partial<InventoryRecord> = {}): InventoryRecord {
  return { serverId: "s1", part: content.part, readAt: 1000, asRoot: false, complete: true, content, failure: null, ...change };
}

/** Открытый порт. */
function port(number: number, change: Partial<InventoryPort> = {}): InventoryPort {
  return { port: number, protocol: "tcp", address: "0.0.0.0", program: null, unit: null, engine: null, programReadAt: null, ...change };
}

const system = record({ part: "system", distro: "Debian GNU/Linux 12", architecture: "x86_64" });
const containers = record({ part: "containers", items: [{ name: "db", image: "postgres:16", state: "running", project: "billing", sites: [] }, { name: "front", image: "app:2", state: "running", project: null, sites: ["who.example"] }] });
const whole: InventoryRecord[] = [
  system,
  record({ part: "sites", items: [{ name: "shop.example.ru", server: "nginx" }], servers: ["nginx"], unreadFiles: 0 }),
  containers,
  record({ part: "services", items: [{ name: "postgresql.service", active: "active", autostart: "enabled" }] }),
  record({ part: "ports", items: [port(8080, { program: "java", unit: "tomcat.service" }), port(443, { program: "nginx" })] }),
];

/** Совпадения в виде `вид текст`; `null` — сервер не подходит. */
function hits(query: string, own: Partial<ServerProfile> = {}, records = whole): string[] | null {
  return findIn(indexServer(server(own), records), query)?.map(({ kind, text }) => `${kind} ${text}`) ?? null;
}

describe("search over the inventory", () => {
  it("finds a site with its source and time", () => {
    expect(findIn(indexServer(server(), whole), "shop.example.ru")).toEqual([{ kind: "site", text: "shop.example.ru", detail: "nginx", readAt: 1000 }]);
    expect(findIn(indexServer(server(), whole), "who.example")).toEqual([{ kind: "site", text: "who.example", detail: "Traefik · front", readAt: 1000 }]);
  });

  it("finds a database both as a service and as an image", () => {
    expect(hits("postgres")).toEqual(["container db", "service postgresql.service"]);
  });

  it("looks for the words in different places", () => {
    expect(hits("acme postgresql")).toEqual(["service postgresql.service"]);
    expect(hits("other postgresql")).toBeNull();
    expect(hits("acme missing")).toBeNull();
  });

  it("compares a number with a whole port", () => {
    expect(hits("80")).toBeNull();
    expect(hits("8080")).toEqual(["port 8080/tcp"]);
    expect(hits("443 nginx")).toEqual(["site shop.example.ru", "port 443/tcp"]);
    expect(hits("443/tcp")).toEqual(["port 443/tcp"]);
    expect(hits("80/tcp")).toBeNull();
    expect(hits("443/udp")).toBeNull();
    expect(hits("tcp")).toEqual(["port 8080/tcp", "port 443/tcp"]);
    // Число в адресе сервера и в заметке по-прежнему находится.
    expect(hits("113")).toEqual([]);
    expect(hits("2026", { notes: "оплачен до 2026" })).toEqual(["notes оплачен до 2026"]);
  });

  it("does not pass an old program off as a new one", () => {
    const old = record({ part: "ports", items: [port(5432, { program: "postgres", programReadAt: 1 })] });
    expect(findIn(indexServer(server(), [old]), "postgres")?.map(({ readAt }) => readAt)).toEqual([1]);
  });

  it("explains nothing when the name or the address matched", () => {
    for (const query of ["web-1", "203.0.113", "acme", "prod", ""]) expect(hits(query), query).toEqual([]);
  });

  it("finds by the card and shows the line of the notes that matched", () => {
    const card = { responsible: "Анна", hosting: "Hetzner", backupPlace: "S3 acme", backupCheckedOn: "2026-12-01", caution: "не трогать базу" };
    expect(hits("анна hetzner", { card })).toEqual(["responsible Анна", "hosting Hetzner"]);
    expect(hits("трогать", { card })).toEqual(["caution не трогать базу"]);
    expect(hits("договор", { notes: "первая строка\nДоговор 17\nпоследняя" })).toEqual(["notes Договор 17"]);
  });

  it("does not depend on the keyboard layout", () => {
    expect(hits("ырщз")).toEqual(["site shop.example.ru"]);
    expect(hits("fyyf", { card: { responsible: "Анна", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" } })).toEqual(["responsible Анна"]);
  });

  it("finds nothing in what was not read", () => {
    const unread = whole.map((item) => ({ ...item, content: null, readAt: null }));
    expect(hits("postgres", {}, unread)).toBeNull();
    expect(hits("postgres", {}, [])).toBeNull();
  });
});

describe("what is known about a server", () => {
  it("is whole only when every part was read to the end", () => {
    expect(isWhole(whole)).toBe(true);
    expect(isWhole([])).toBe(false);
    expect(isWhole(whole.slice(1))).toBe(false);
    expect(isWhole([...whole.slice(1), record({ part: "system", distro: null, architecture: null }, { complete: false })])).toBe(false);
    expect(isWhole([...whole.slice(1), { ...system, failure: { at: 2, gap: "failed", detail: "" } }])).toBe(false);
  });

  it("names the parts that root could tell more about", () => {
    expect(partsForRoot(whole)).toEqual([]);
    const closed = record({ part: "sites", items: [], servers: ["nginx"], unreadFiles: 1 }, { complete: false });
    const nameless = record({ part: "ports", items: [port(1)] });
    expect(partsForRoot([closed, nameless])).toEqual(["sites", "ports"]);
    expect(partsForRoot([{ ...closed, asRoot: true }, { ...nameless, asRoot: true }])).toEqual([]);
    expect(partsForRoot([{ ...containers, content: null, failure: { at: 2, gap: "needsRoot", detail: "" } }])).toEqual(["containers"]);
    expect(partsForRoot([{ ...containers, failure: { at: 2, gap: "failed", detail: "" } }])).toEqual([]);
  });
});
