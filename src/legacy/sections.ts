/**
 * Соответствие разделов дерева старым экранам и их внутренним вкладкам.
 * Разделов, которые уже показывает каркас (`src/app/screens.ts`), здесь нет.
 */
import type { SectionId } from "../shared/sections";
import type { AdministrationTab, View } from "./types";

/** Старый экран и вкладки внутри него. */
export interface LegacyLocation {
  view: View;
  administrationTab?: AdministrationTab;
}

/** Разделы, которые ещё показывает старый код. */
type LegacySection = Exclude<SectionId, "overview" | "files" | "services" | "containers" | "images" | "volumes" | "container-networks">;

const locations: Record<LegacySection, LegacyLocation> = {
  terminal: { view: "terminal" },
  processes: { view: "processes" },
  cron: { view: "cron" },
  packages: { view: "packages" },
  maintenance: { view: "administration", administrationTab: "actions" },
  disk: { view: "disk" },
  compose: { view: "compose" },
  sockets: { view: "network" },
  firewall: { view: "administration", administrationTab: "firewall" },
  tunnels: { view: "tunnels" },
  users: { view: "accounts" },
  "ssh-keys": { view: "administration", administrationTab: "keys" },
  security: { view: "administration", administrationTab: "security" },
  logs: { view: "logs" },
  commands: { view: "commands" },
};

/** Показывает ли раздел старый код. */
export function isLegacySection(section: SectionId): section is LegacySection {
  return Object.hasOwn(locations, section);
}

/** Старый экран для раздела. Просьба показать раздел каркаса — ошибка в каркасе. */
export function viewOf(section: SectionId): LegacyLocation {
  if (!isLegacySection(section)) throw new Error(`The old interface has no screen for ${section}`);
  return locations[section];
}

/** Раздел для старого экрана: нужен, когда переход сделал сам старый код. */
export function sectionOf(current: Required<LegacyLocation>): SectionId {
  for (const id of Object.keys(locations) as LegacySection[]) {
    const location = locations[id];
    if (location.view !== current.view) continue;
    if (location.administrationTab && location.administrationTab !== current.administrationTab) continue;
    return id;
  }
  throw new Error(`No section shows the old screen ${current.view}`);
}
