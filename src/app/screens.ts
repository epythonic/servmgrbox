/**
 * Экраны разделов, которые рисует каркас. Раздела здесь нет — значит, его
 * пока показывает старый код. Перенесённый экран получает здесь строку, а его
 * старый вариант удаляется из `src/legacy/`.
 *
 * Экран получает свойство `server` (сервер вкладки) и может послать событие
 * `open` с именем раздела, который нужно открыть, и целью внутри него. Подключением он не
 * занимается: к моменту показа сеанс сервера уже открыт.
 */
import type { Component } from "vue";
import CommandsScreen from "@/features/commands/CommandsScreen.vue";
import ComposeScreen from "@/features/compose/ComposeScreen.vue";
import ContainersScreen from "@/features/containers/ContainersScreen.vue";
import ImagesScreen from "@/features/containers/ImagesScreen.vue";
import NetworksScreen from "@/features/containers/NetworksScreen.vue";
import VolumesScreen from "@/features/containers/VolumesScreen.vue";
import CronScreen from "@/features/cron/CronScreen.vue";
import DiskScreen from "@/features/disk/DiskScreen.vue";
import FilesScreen from "@/features/files/FilesScreen.vue";
import FirewallScreen from "@/features/firewall/FirewallScreen.vue";
import MaintenanceScreen from "@/features/maintenance/MaintenanceScreen.vue";
import OverviewScreen from "@/features/overview/OverviewScreen.vue";
import PackagesScreen from "@/features/packages/PackagesScreen.vue";
import ProcessesScreen from "@/features/processes/ProcessesScreen.vue";
import ServicesScreen from "@/features/services/ServicesScreen.vue";
import SecurityScreen from "@/features/security/SecurityScreen.vue";
import SocketsScreen from "@/features/sockets/SocketsScreen.vue";
import KeysScreen from "@/features/ssh-keys/KeysScreen.vue";
import TunnelsScreen from "@/features/tunnels/TunnelsScreen.vue";
import UsersScreen from "@/features/users/UsersScreen.vue";
import type { SectionId } from "@/shared/sections";

const screens: Partial<Record<SectionId, Component>> = {
  overview: OverviewScreen,
  processes: ProcessesScreen,
  files: FilesScreen,
  disk: DiskScreen,
  services: ServicesScreen,
  cron: CronScreen,
  packages: PackagesScreen,
  maintenance: MaintenanceScreen,
  containers: ContainersScreen,
  images: ImagesScreen,
  volumes: VolumesScreen,
  "container-networks": NetworksScreen,
  compose: ComposeScreen,
  users: UsersScreen,
  "ssh-keys": KeysScreen,
  security: SecurityScreen,
  firewall: FirewallScreen,
  sockets: SocketsScreen,
  tunnels: TunnelsScreen,
  commands: CommandsScreen,
};

/** Экран каркаса для раздела; `null` — раздел показывает старый код. */
export function screenOf(section: SectionId): Component | null {
  return screens[section] ?? null;
}
