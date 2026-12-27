/** Проверки полей формы: что мешает сохранить, что уходит бэкенду и что даёт импорт. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ServerProfile, SshConfigEntry } from "@/shared/api/models";
import { useAgentLogins } from "@/shared/lib/agent-logins";
import { dayOf, applyEntry, draftOf, fieldsOf, findJump, newFields, portNumber, possibleJumps, problemsOf, routeTo, undoEntry } from "./server-form";
import { useServers } from "./store";

const backend = vi.hoisted(() => ({ listServers: vi.fn<() => Promise<ServerProfile[]>>() }));
vi.mock("@/shared/api/servers", () => backend);

/** Сохранённый сервер. */
function server(id: string, change: Partial<ServerProfile> = {}): ServerProfile {
  return { id, name: id, host: `${id}.example`, username: "root", port: 22, authMethod: "password", tags: [], notes: "", card: { responsible: "", hosting: "", backupPlace: "", backupCheckedOn: "", caution: "" }, favorite: false, createdAt: "", updatedAt: "", ...change };
}

/** Запись `~/.ssh/config`. */
function entry(change: Partial<SshConfigEntry> = {}): SshConfigEntry {
  return { alias: "web", host: "10.0.0.1", username: "anna", port: 2200, keyPath: null, agent: null, jump: null, partial: false, ...change };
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
    fields.secrets.keyPassphrase = { mode: "clear", value: "" };
    fields.secrets.sudoPassword = { mode: "clear", value: "" };
    expect(draftOf(identity, fields).secrets).toEqual({ password: { kind: "set", value: " spaces stay " }, keyPassphrase: kept, sudoPassword: { kind: "clear" } });
  });

  it("send no secret of the login that is not chosen and keep it in the form", () => {
    const fields = newFields();
    fields.authMethod = "privateKey";
    fields.secrets.password = { mode: "set", value: "typed" };
    fields.secrets.keyPassphrase = { mode: "set", value: "phrase" };
    const identity = { id: "web", isNew: true };
    expect(draftOf(identity, fields).secrets).toMatchObject({ password: { kind: "keep" }, keyPassphrase: { kind: "set", value: "phrase" } });
    fields.authMethod = "password";
    expect(draftOf(identity, fields).secrets).toMatchObject({ password: { kind: "set", value: "typed" }, keyPassphrase: { kind: "keep" } });
  });

  it("carry the card of a server and share it with nobody", () => {
    const card = { responsible: "Anna", hosting: "", backupPlace: "S3", backupCheckedOn: "2026-12-01", caution: "call first" };
    const source = server("web", { card });
    const fields = fieldsOf(source);
    expect(draftOf({ id: "web", isNew: false }, fields).card).toEqual(card);
    fields.card.caution = "";
    expect(source.card.caution).toBe("call first");
    expect(Object.values(newFields().card).join("")).toBe("");
  });

  it("write today by the calendar of this computer", () => {
    expect(dayOf(new Date(2026, 0, 5, 23, 59))).toBe("2026-01-05");
    expect(dayOf(new Date(2026, 11, 27, 0, 1))).toBe("2026-12-27");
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
    const { notes, trace } = applyEntry(fields, entry({ keyPath: "/keys/one", jump }), [gate]);
    expect(notes).toEqual({ partial: false, missingJump: null, severalJumps: false });
    expect(fields).toMatchObject({ name: "web", host: "10.0.0.1", port: "2200", username: "anna", authMethod: "privateKey", keyPath: "/keys/one", jumpHostId: "gate", notes: "mine", groupName: "home" });
    // Другая запись не получает пользователя и ключ прежней, а чужой промежуточный сервер назван.
    undoEntry(fields, trace);
    expect(fields).toEqual({ ...newFields(), notes: "mine", groupName: "home" });
    expect(applyEntry(fields, entry({ alias: "db", username: null, partial: true, jump: { ...jump, name: "root@gate", username: "root" } }), [gate]).notes).toEqual({ partial: true, missingJump: "root@gate", severalJumps: false });
    expect(fields).toMatchObject({ name: "db", username: "root", authMethod: "password", keyPath: "", jumpHostId: "" });
    expect(findJump([gate], { ...jump, username: null })).toBe(gate);
  });

  it("lead to the agent of an entry and give up its address with the key", () => {
    const fields = newFields();
    const agent = { path: "/run/agent.sock", key: null };
    const { trace } = applyEntry(fields, entry({ agent }), []);
    expect(fields).toMatchObject({ authMethod: "agent", agentPath: "/run/agent.sock", agentKey: "" });
    undoEntry(fields, trace);
    expect(fields).toEqual(newFields());
    // Ключ, выбранный после импорта, остаётся вместе с агентом, у которого он есть.
    const again = applyEntry(fields, entry({ agent }), []).trace;
    fields.agentKey = "ssh-ed25519 AAAA mine";
    undoEntry(fields, again);
    expect(fields).toMatchObject({ authMethod: "agent", agentPath: "/run/agent.sock", agentKey: "ssh-ed25519 AAAA mine", host: "" });
    // Файл закрытого ключа важнее агента.
    const both = newFields();
    applyEntry(both, entry({ keyPath: "/keys/one", agent }), []);
    expect(both).toMatchObject({ authMethod: "privateKey", keyPath: "/keys/one", agentPath: "" });
  });

  it("ask for the key of an agent and send nothing of the other logins", () => {
    const fields = { ...newFields(), name: "web", host: "web", authMethod: "agent" as const, agentPath: " ~/agent.sock ", keyPath: "/keys/one" };
    fields.secrets.password = { mode: "set", value: "typed" };
    fields.secrets.keyPassphrase = { mode: "set", value: "phrase" };
    expect(problemsOf(fields)).toEqual([{ field: "agentKey", reason: "notChosen" }]);
    fields.agentKey = "ssh-ed25519 AAAA mine";
    expect(problemsOf(fields)).toEqual([]);
    const draft = draftOf({ id: "web", isNew: true }, fields);
    expect(draft).toMatchObject({ authMethod: "agent", agentKey: "ssh-ed25519 AAAA mine", agentPath: "~/agent.sock", secrets: { password: { kind: "keep" }, keyPassphrase: { kind: "keep" } } });
    expect(draft.keyPath).toBeUndefined();
    expect(draftOf({ id: "web", isNew: true }, { ...fields, authMethod: "password" }).agentKey).toBeUndefined();
  });

  it("keep what was corrected after an entry when another one is chosen", () => {
    const fields = newFields();
    const { trace } = applyEntry(fields, entry({ keyPath: "/keys/one" }), []);
    fields.username = "boris";
    fields.keyPath = "/keys/mine";
    undoEntry(fields, trace);
    expect(fields).toMatchObject({ name: "", host: "", port: "22", username: "boris", authMethod: "privateKey", keyPath: "/keys/mine" });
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

  it("knows which servers are entered through an agent, also on the way", () => {
    const servers = useServers();
    const logins = useAgentLogins();
    for (const next of [server("gate", { authMethod: "agent" }), server("inner", { jumpHostId: "gate" }), server("other")]) servers.put(next);
    expect(["gate", "inner", "other"].map(logins.isUsedBy)).toEqual([true, true, false]);
    expect(logins.checkWarning("inner")).toHaveLength(1);
    expect(logins.checkWarning("other")).toEqual([]);
    servers.drop("gate");
    expect(logins.isUsedBy("inner")).toBe(false);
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
    servers.openForm("edit", "c", { field: "password", method: "password" });
    expect(servers.form).toMatchObject({ server: { id: "c" }, correction: { field: "password", method: "password" } });
  });
});
