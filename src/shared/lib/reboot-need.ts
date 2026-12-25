/** Нужна ли серверу перезагрузка — словами; общее для «Пакетов» и «Обслуживания». */
import type { RebootNeed } from "../api/models";

/** Сколько пакетов, попросивших перезагрузку, назвать. */
const namedPackages = 5;

/** Ключ словаря и подстановки. */
export interface RebootText {
  key: "flag" | "flagUnnamed" | "newerKernel" | "kernelRemoved" | "tool" | "notNeeded" | "unknown";
  params: { running: string; installed: string; packages: string };
}

/** Чем сказать об ответе сервера; ключ лежит в словаре `rebootNeed`. */
export function rebootText(need: RebootNeed): RebootText {
  const params = { running: need.running, installed: "", packages: "" };
  if (need.state !== "needed") return { key: need.state, params };
  const { reason } = need;
  if (reason.kind === "newerKernel") return { key: "newerKernel", params: { ...params, installed: reason.installed } };
  if (reason.kind !== "flag") return { key: reason.kind, params };
  if (!reason.packages.length) return { key: "flagUnnamed", params };
  const packages = reason.packages.slice(0, namedPackages).join(", ") + (reason.packages.length > namedPackages ? "…" : "");
  return { key: "flag", params: { ...params, packages } };
}
