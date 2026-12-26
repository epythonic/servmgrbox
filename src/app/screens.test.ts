/** Проверки разделов: место в дереве, экран и названия операций. */
import { describe, expect, it } from "vitest";
import { ru } from "@/shared/i18n/ru";
import { operationKinds } from "@/shared/lib/operation-queue";
import { isScreenId, navigation, sections, tools } from "@/shared/sections";
import { screens } from "./screens";

describe("sections", () => {
  it("are all in the tree exactly once", () => {
    const ids = navigation.flatMap((item) => (item.kind === "group" ? [...item.children] : [item.id]));
    expect(ids.sort()).toEqual(Object.keys(sections).sort());
  });

  it("have a screen or open the panel, but not both", () => {
    expect([...Object.keys(screens), ...tools].sort()).toEqual(Object.keys(sections).sort());
    expect(["overview", "terminal", "logs", "holograms"].map(isScreenId)).toEqual([true, false, false, false]);
  });
});

describe("operations", () => {
  it("all have a name in the operation bar", () => {
    expect(Object.keys(ru.operations.names).sort()).toEqual(Object.keys(operationKinds).sort());
  });
});
