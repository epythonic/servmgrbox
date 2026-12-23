/**
 * Границы слоёв интерфейса.
 *
 * Правило смотрит, из какой папки `src/` файл и что он импортирует, и
 * запрещает связи, из-за которых экраны снова срослись бы в одно целое:
 * обращение к Tauri мимо `shared/api`, раздел из раздела, общий код из
 * каркаса, старый код мимо моста.
 */
import path from "node:path";

/** Единственный файл старого кода, доступный каркасу и разделам. */
const BRIDGE = "legacy/bridge";

/** Слой файла по его пути внутри `src/`; `null`, если файл лежит вне слоёв. */
function layerOf(inside) {
  const [top, second] = inside.split("/");
  if (top === "features") return { name: "features", feature: second };
  if (["app", "shared", "legacy"].includes(top)) return { name: top };
  return null;
}

/** Путь внутри `src/` для импорта `@/...` или относительного; `null` для пакетов. */
function resolveInside(source, file, root) {
  const absolute = source.startsWith("@/")
    ? path.posix.join(root, source.slice(2))
    : source.startsWith(".") ? path.posix.join(path.posix.dirname(file), source) : null;
  return absolute?.startsWith(`${root}/`) ? absolute.slice(root.length + 1) : null;
}

/** Причина, по которой такой импорт запрещён; `null`, если он разрешён. */
function violation(from, fromInside, source, inside) {
  if (from.name === "legacy") {
    const target = inside && layerOf(inside);
    return target && !["legacy", "shared"].includes(target.name) ? "legacyUpwards" : null;
  }
  if (source.startsWith("@tauri-apps/")) return fromInside.startsWith("shared/api/") ? null : "tauri";
  const target = inside && layerOf(inside);
  if (!target) return null;
  if (from.name === "shared" && target.name !== "shared") return "sharedUpwards";
  if (target.name === "legacy" && inside.replace(/\.ts$/, "") !== BRIDGE) return "legacyBridge";
  if (from.name === "features" && target.name === "app") return "featureUpwards";
  if (from.name === "features" && target.name === "features" && target.feature !== from.feature) return "crossFeature";
  return null;
}

/** @type {import("eslint").Rule.RuleModule} */
export const layers = {
  meta: {
    type: "problem",
    schema: [],
    messages: {
      tauri: "Tauri commands and events belong in shared/api.",
      sharedUpwards: "shared must not import app, features or legacy.",
      legacyBridge: "The old interface is reachable only through legacy/bridge.",
      featureUpwards: "A feature must not import app.",
      crossFeature: "A feature must not import another feature; move the code to shared.",
      legacyUpwards: "The old interface must not import app or features.",
    },
  },
  create(context) {
    const file = context.filename.split(path.sep).join("/");
    const at = file.lastIndexOf("/src/");
    if (at < 0) return {};
    const root = file.slice(0, at + 4);
    const fromInside = file.slice(root.length + 1);
    const from = layerOf(fromInside);
    if (!from) return {};
    const check = (node) => {
      const source = node?.type === "Literal" ? node.value : null;
      if (typeof source !== "string") return;
      const messageId = violation(from, fromInside, source, resolveInside(source, file, root));
      if (messageId) context.report({ node, messageId });
    };
    return {
      ImportDeclaration: (node) => check(node.source),
      ImportExpression: (node) => check(node.source),
      ExportNamedDeclaration: (node) => check(node.source),
      ExportAllDeclaration: (node) => check(node.source),
    };
  },
};
