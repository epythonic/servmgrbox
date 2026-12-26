/** Проверки полей формы: что мешает сохранить, что уходит бэкенду и что даёт импорт. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ServerProfile, SshConfigEntry } from "@/shared/api/models";
import { applyEntry, draftOf, fieldsOf, findJump, newFields, portNumber, possibleJumps, problemsOf, routeTo } from "./server-form";
import { useServers } from "./store";

const backend = vi.hoisted(() => ({ listServers: vi.fn<() => Promise<ServerProfile[]>>() }));
vi.mock("@/shared/api/servers", () => backend);

/** Сохранённый сервер. */
function server(id: string, change: Partial<ServerProfile> = {}): ServerProfile {
  return { id, name: id, host: `${id}.example`, username: "root", port: 22, authMethod: "password", tags: [], notes: "", favorite: false, createdAt: "", updatedAt: "", ...change };
}

/** Запись `~/.ssh/config`. */
function entry(change: Partial<SshConfigEntry> = {}): SshConfigEntry {
  return { alias: "web", host: "10.0.0.1", username: "anna", port: 2200, keyPath: null, jump: null, partial: false, ...change };
}

describe("fields of the server form", () => {
  it("name every field that is missing and never turn an empty port into zero", () => {
    expect(problemsOf(newFields()).map(({ field }) => field)).toEqual(["name", "host"]);
    const fields = { ...newFields(), name: "web", host: "web", authMethod: "privateKey" as const, port: "" };
    expect(problemsOf(fields)).toEqual([{ field: "keyPath", reason: "empty" }, { field: "port", reason: "badPort" }]);
    expect(["22", " 65535 ", "0", "65536", "22a", "-1", "1e3", ""].map(portNumber)).toEqual([22, 65_535, null, null, null, null, null, null]);
  });

  it("change only the secrets the user decided about", () => {
    const fields = fieldsOf(server("web", { tags: ["prod", "api"] }));
    const identity = { id: "web", isNew: false };
    const kept = { kind: "keep" };
    expect(draftOf(identity, fields)).toMatchObject({ id: "web", isNew: false, port: 22, tags: ["prod", "api"], secrets: { password: kept, keyPassphrase: kept, sudoPassword: kept } });
    fields.secrets.password = { mode: "set", value: " spaces stay " };
    fields.secrets.keyPassphrase = { mode: "set", value: "" };
    fields.secrets.sudoPassword = { mode: "clear", value: "" };
    expect(draftOf(identity, fields).secrets).toEqual({ password: { kind: "set", value: " spaces stay " }, keyPassphrase: kept, sudoPassword: { kind: "clear" } });
  });

  it("offer only the jumps that do not lead back", () => {
    const servers = [server("gate"), server("inner", { jumpHostId: "gate" }), server("deep", { jumpHostId: "inner" }), server("other")];
    expect(routeTo(servers, "deep").map(({ id }) => id)).toEqual(["gate", "inner", "deep"]);
    expect(possibleJumps(servers, "inner").map(({ id }) => id)).toEqual(["gate", "other"]);
    // Испорченная база с кругом не вешает форму.
    expect(routeTo([server("a", { jumpHostId: "b" }), server("b", { jumpHostId: "a" })], "a")).toHaveLength(2);
  });

  it("are filled from an entry and keep what the file does not have", () => {
    const fields = { ...newFields(), notes: "mine", groupName: "home" };
    const gate = server("gate", { host: "Gate.example", username: "ops" });
    const jump = { name: "gate", host: "gate.example", username: "ops", port: 22, several: false };
    expect(applyEntry(fields, entry({ keyPath: "/keys/one", jump }), [gate])).toEqual({ partial: false, missingJump: null, severalJumps: false });
    expect(fields).toMatchObject({ name: "web", host: "10.0.0.1", port: "2200", username: "anna", authMethod: "privateKey", keyPath: "/keys/one", jumpHostId: "gate", notes: "mine", groupName: "home" });
    // Запись без пользователя и ключа их не трогает, а чужой промежуточный сервер назван.
    expect(applyEntry(fields, entry({ alias: "db", username: null, partial: true, jump: { ...jump, name: "root@gate", username: "root" } }), [gate])).toEqual({ partial: true, missingJump: "root@gate", severalJumps: false });
    expect(fields).toMatchObject({ name: "web", username: "anna", keyPath: "/keys/one", jumpHostId: "" });
    expect(findJump([gate], { ...jump, username: null })).toBe(gate);
  });
});

describe("the list of servers", () => {
  beforeEach(() => { setActivePinia(createPinia()); });

  it("tells a failed reading from an empty list and reads again", async () => {
    const servers = useServers();
    backend.listServers.mockRejectedValueOnce(new Error("locked"));
    await servers.load();
    expect([servers.ready, servers.failure]).toEqual([false, new Error("locked")]);
    backend.listServers.mockResolvedValueOnce([server("a")]);
    await servers.load();
    expect([servers.ready, servers.failure, servers.nameOf("a"), servers.nameOf("gone")]).toEqual([true, null, "a", "gone"]);
  });

  it("follows what was saved and deleted", () => {
    const servers = useServers();
    for (const id of ["b", "a"]) servers.put(server(id, { jumpHostId: id === "a" ? "b" : undefined }));
    servers.put(server("c", { favorite: true }));
    expect(servers.list.map(({ id }) => id)).toEqual(["c", "a", "b"]);
    servers.drop("b");
    expect(servers.list.map(({ id, jumpHostId }) => [id, jumpHostId])).toEqual([["c", undefined], ["a", undefined]]);
    servers.openForm("copy", "gone");
    expect(servers.form).toBeNull();
    servers.openForm("edit", "a");
    expect(servers.form).toMatchObject({ kind: "edit", server: { id: "a" } });
  });
});
