/** Проверяет, что каждая граница слоёв действительно ловится. */
import path from "node:path";
import { Linter } from "eslint";
import { describe, expect, it } from "vitest";
import { layers } from "./layers.js";

/** Имена нарушений, найденных в одном импорте из файла `file`. */
function report(file, source) {
  const linter = new Linter();
  return linter
    .verify(`import "${source}";`, [{ files: ["**/*.ts"], plugins: { local: { rules: { layers } } }, rules: { "local/layers": "error" } }], { filename: path.resolve("src", file) })
    .map((message) => message.messageId ?? message.message);
}

describe("layers", () => {
  it.each([
    ["app/App.ts", "@tauri-apps/api/core", "tauri"],
    ["shared/lib/a.ts", "@tauri-apps/api/core", "tauri"],
    ["shared/ui/a.ts", "@/app/store", "sharedUpwards"],
    ["shared/api/a.ts", "../../features/servers/a", "sharedUpwards"],
    ["app/a.ts", "@/legacy/main", "legacyBridge"],
    ["features/servers/a.ts", "../../legacy/main", "legacyBridge"],
    ["features/servers/a.ts", "@/app/store", "featureUpwards"],
    ["features/servers/a.ts", "@/features/settings/a", "crossFeature"],
    ["features/servers/a.ts", "../settings/a", "crossFeature"],
    ["legacy/main.ts", "../app/store", "legacyUpwards"],
  ])("%s does not import %s", (file, source, expected) => {
    expect(report(file, source)).toEqual([expected]);
  });

  it.each([
    ["shared/api/a.ts", "@tauri-apps/api/core"],
    ["legacy/main.ts", "@tauri-apps/api/core"],
    ["legacy/main.ts", "../shared/api/models"],
    ["app/a.ts", "@/legacy/bridge"],
    ["app/a.ts", "@/features/servers/a"],
    ["features/servers/a.ts", "./b"],
    ["features/servers/a.ts", "@/shared/ui/a"],
    ["app/a.ts", "vue"],
  ])("%s may import %s", (file, source) => {
    expect(report(file, source)).toEqual([]);
  });
});
