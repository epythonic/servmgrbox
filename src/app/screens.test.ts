/** Проверка реестра: каждый раздел показывает либо каркас, либо старый код, но не оба и не никто. */
import { describe, expect, it } from "vitest";
import { isLegacySection } from "@/legacy/bridge";
import { isSectionId, sections } from "@/shared/sections";
import { screenOf } from "./screens";

describe("screens", () => {
  it("cover every section exactly once together with the old interface", () => {
    for (const id of Object.keys(sections).filter(isSectionId)) {
      expect(screenOf(id) !== null, id).toBe(!isLegacySection(id));
    }
  });
});
