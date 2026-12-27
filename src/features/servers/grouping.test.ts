/** Проверки порядка и групп в списке серверов. */
import { describe, expect, it } from "vitest";
import type { ServerProfile } from "@/shared/api/models";
import { groupServers } from "./grouping";

/** Сервер с именем и тем, что влияет на порядок. */
function server(name: string, extra: Partial<ServerProfile> = {}): ServerProfile {
  return { id: name, name, host: `${name}.example.net`, username: "root", port: 22, authMethod: "password", tags: [], notes: "", card: { responsible: "", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }, favorite: false, createdAt: "", updatedAt: "", ...extra };
}

/** Группы в виде `имя: серверы`. */
function names(servers: ServerProfile[], query = ""): string[] {
  return groupServers(servers, query).map((group) => `${group.name || "-"}: ${group.servers.map((item) => item.name).join(" ")}`);
}

describe("server list", () => {
  it("puts favorites first, then recent servers, then the rest by name", () => {
    const servers = [server("d"), server("c"), server("old", { lastConnectedAt: "2026-01-01" }), server("new", { lastConnectedAt: "2026-05-01" }), server("star", { favorite: true })];
    expect(names(servers)).toEqual(["-: star new old c d"]);
  });

  it("joins groups that look the same and leaves servers without a group for the end", () => {
    const servers = [server("a"), server("b", { groupName: "Prod" }), server("c", { groupName: " prod\u200B " }), server("d", { groupName: "Test" })];
    expect(names(servers)).toEqual(["Prod: b c", "Test: d", "-: a"]);
  });

  it("searches notes and tags in any layout", () => {
    const card = { responsible: "Анна", hosting: "Hetzner", backupPlace: "", backupCheckedOn: "", caution: "" };
    expect(groupServers([server("a", { card }), server("b")], "анна hetzner").flatMap(({ servers: found }) => found.map(({ id }) => id))).toEqual(["a"]);
    const servers = [server("a", { notes: "Резервная копия" }), server("b", { tags: ["nginx"] })];
    expect(names(servers, "htpthd")).toEqual(["-: a"]);
    expect(names(servers, "тпштч")).toEqual(["-: b"]);
    expect(names(servers, "missing")).toEqual([]);
  });
});
