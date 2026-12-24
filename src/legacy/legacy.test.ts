/** Проверки соответствия старого кода каркасу: разделы и названия операций. */
import { describe, expect, it } from "vitest";
import { ru } from "../shared/i18n/ru";
import { operationKinds } from "../shared/lib/operation-queue";
import { navigation, sections } from "../shared/sections";
import { remoteOperationLabels } from "./command-client";
import { isLegacySection, sectionOf, viewOf } from "./sections";

describe("sections", () => {
  const ids = navigation.flatMap((item) => (item.kind === "group" ? [...item.children] : [item.id]));

  it("are all in the tree exactly once", () => {
    expect([...ids].sort()).toEqual(Object.keys(sections).sort());
  });

  it("survive the way to the old screen and back", () => {
    for (const id of ids.filter(isLegacySection)) {
      const location = viewOf(id);
      expect(sectionOf({ dockerTab: "volumes", containerPlatformTab: "runtime", administrationTab: "keys", ...location }), id).toBe(id);
    }
  });
});

describe("a section of the shell", () => {
  it("has no old screen, and asking for one is an error", () => {
    expect(isLegacySection("overview")).toBe(false);
    expect(() => viewOf("overview")).toThrow("no screen for overview");
  });
});

describe("operations", () => {
  it("all have a kind, a name in the operation bar and a label on the old screens", () => {
    const commands = Object.keys(operationKinds).sort();
    expect(Object.keys(ru.operations.names).sort()).toEqual(commands);
    expect(Object.keys(remoteOperationLabels).sort()).toEqual(commands);
  });
});
