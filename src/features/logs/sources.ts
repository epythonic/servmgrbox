/** Источники журнала: имя для вкладки, сравнение и то, что источник понимает. */
import type { LogOrigin, LogSource, ServerCapabilities } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import type { SectionTarget } from "@/shared/sections";

/** Вид источника по порядку показа. */
export const sourceKinds = ["system", "service", "container", "compose", "file"] as const satisfies readonly LogSource["kind"][];

/** Имя источника: то, что стоит на вкладке. */
export function sourceName(source: LogSource): string {
  const { t } = i18n.global;
  switch (source.kind) {
    case "system": return t("logs.source.system");
    case "service":
    case "container": return source.name;
    case "compose": return source.service === null ? source.project : `${source.project} / ${source.service}`;
    case "file": return source.container === null ? source.path : `${source.container}:${source.path}`;
  }
}

/** Один ли это журнал. */
export function sameSource(one: LogSource, other: LogSource): boolean {
  return one.kind === other.kind && sourceName(one) === sourceName(other);
}

/** Журнал, который попросил другой раздел; `null`, если просили не журнал. */
export function sourceOf(target: SectionTarget): LogSource | null {
  if (target.kind === "serviceLogs") return { kind: "service", name: target.service };
  if (target.kind === "logs") return { kind: "container", name: target.container };
  if (target.kind === "composeLogs") return { kind: "compose", project: target.project, service: target.service ?? null };
  return null;
}

/** Чего не хватает серверу для этого источника; `null` — он доступен или возможности ещё не известны. */
export function missingFor(kind: LogSource["kind"], capabilities: ServerCapabilities | null): "journal" | "containers" | null {
  if (!capabilities) return null;
  if (kind === "service") return capabilities.systemd && capabilities.journalctl ? null : "journal";
  if (kind === "container" || kind === "compose") return capabilities.docker || capabilities.podman ? null : "containers";
  return null;
}

/** Понимает ли источник начальное время. */
export function knowsPeriod(origin: LogOrigin): boolean {
  return origin.kind === "journal" || origin.kind === "program";
}
