/** Соответствие разделов дерева старым экранам и их внутренним вкладкам. */
import type { SectionId } from "../shared/sections";
import type { AdministrationTab, ContainerPlatformTab, DockerSection, View } from "./types";

/** Старый экран и вкладки внутри него. */
export interface LegacyLocation {
  view: View;
  dockerTab?: DockerSection;
  containerPlatformTab?: ContainerPlatformTab;
  administrationTab?: AdministrationTab;
}

const locations: Record<SectionId, LegacyLocation> = {
  overview: { view: "dashboard" },
  terminal: { view: "terminal" },
  processes: { view: "processes" },
  services: { view: "services" },
  cron: { view: "cron" },
  packages: { view: "packages" },
  maintenance: { view: "administration", administrationTab: "actions" },
  files: { view: "files" },
  disk: { view: "disk" },
  containers: { view: "docker", containerPlatformTab: "runtime", dockerTab: "containers" },
  images: { view: "docker", containerPlatformTab: "runtime", dockerTab: "images" },
  volumes: { view: "docker", containerPlatformTab: "runtime", dockerTab: "volumes" },
  "container-networks": { view: "docker", containerPlatformTab: "runtime", dockerTab: "networks" },
  compose: { view: "docker", containerPlatformTab: "compose" },
  sockets: { view: "network" },
  firewall: { view: "administration", administrationTab: "firewall" },
  tunnels: { view: "tunnels" },
  users: { view: "accounts" },
  "ssh-keys": { view: "administration", administrationTab: "keys" },
  security: { view: "administration", administrationTab: "security" },
  logs: { view: "logs" },
  commands: { view: "commands" },
};

/** Старый экран для раздела. */
export function viewOf(section: SectionId): LegacyLocation {
  return locations[section];
}

/** Раздел для старого экрана: нужен, когда переход сделал сам старый код. */
export function sectionOf(current: Required<LegacyLocation>): SectionId {
  for (const id of Object.keys(locations) as SectionId[]) {
    const location = locations[id];
    if (location.view !== current.view) continue;
    if (location.administrationTab && location.administrationTab !== current.administrationTab) continue;
    if (location.containerPlatformTab && location.containerPlatformTab !== current.containerPlatformTab) continue;
    if (location.dockerTab && location.dockerTab !== current.dockerTab) continue;
    return id;
  }
  return "overview";
}
