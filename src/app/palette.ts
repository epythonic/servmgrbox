/** Что находит палитра. Она только переводит на другой экран и ничего не меняет на сервере. */
import type { ServerCapabilities, ServerProfile } from "@/shared/api/models";
import { dictionaries } from "@/shared/i18n";
import { matchesQuery } from "@/shared/lib/keyboard-layout";
import { groupOf, missingRequirement, navigation, sections, type Requirement, type SectionId } from "@/shared/sections";
import type { IconName } from "@/shared/ui/icon-paths";

/** Куда ведёт строка палитры. */
export type PaletteTarget =
  | { kind: "server"; server: ServerProfile }
  | { kind: "section"; id: SectionId; missing: Requirement | null }
  | { kind: "app"; id: "serverList" | "settings" };

/** Строка палитры. */
export type PaletteEntry = PaletteTarget & { key: string; icon: IconName };

/** Группа строк с общим заголовком. */
export interface PaletteGroup {
  id: "servers" | "sections" | "app";
  entries: PaletteEntry[];
}

/** Что известно каркасу в момент поиска. */
export interface PaletteContext {
  servers: readonly ServerProfile[];
  /** Сервер выбранной вкладки; без него разделы не предлагаются. */
  current: ServerProfile | null;
  capabilities: ServerCapabilities | null;
}

/** Другие слова, которыми называют разделы. */
const aliases: Partial<Record<SectionId, string>> = {
  overview: "dashboard главная",
  terminal: "shell ssh консоль",
  processes: "top htop kill",
  services: "systemd systemctl демоны",
  cron: "crontab расписание планировщик",
  packages: "apt apk пакетный менеджер установка программ",
  maintenance: "reboot перезагрузка выключение кэш",
  files: "sftp папки файлы",
  disk: "df du диск",
  containers: "docker podman",
  images: "docker podman",
  volumes: "docker podman",
  "container-networks": "docker podman",
  compose: "docker podman",
  sockets: "ports sockets connections ss netstat порты сокеты соединения",
  firewall: "ufw firewalld брандмауэр порты",
  tunnels: "forwarding socks5 проброс портов",
  users: "accounts sudo passwd учётные записи",
  "ssh-keys": "authorized_keys доступ",
  security: "updates apt обновления",
  logs: "journal syslog логи",
  commands: "scripts скрипты",
};

/** Сколько серверов предлагать, пока ничего не набрано. */
const suggestedServers = 5;

/** Все слова, по которым находится раздел: названия на обоих языках, группа и синонимы. */
function sectionWords(id: SectionId): string {
  const group = groupOf(id);
  const names = Object.values(dictionaries).flatMap((messages) => [messages.sections[id], group ? messages.groups[group] : ""]);
  return [...names, aliases[id] ?? ""].join(" ");
}

/** Все слова, по которым находится сервер. */
function serverWords(server: ServerProfile): string {
  return [server.name, server.host, server.username, server.groupName ?? "", ...server.tags].join(" ");
}

/** Собирает строки палитры для запроса. Пустые группы не возвращаются. */
export function searchPalette(query: string, { servers, current, capabilities }: PaletteContext): PaletteGroup[] {
  const others = servers.filter((server) => matchesQuery(serverWords(server), query) && (query.trim() || server.id !== current?.id));
  const serverEntries = (query.trim() ? others : others.slice(0, suggestedServers)).map((server): PaletteEntry => ({ kind: "server", server, key: `server:${server.id}`, icon: "stack" }));
  const sectionEntries = current
    ? navigation
        .flatMap((item) => (item.kind === "group" ? [...item.children] : [item.id]))
        .filter((id) => matchesQuery(sectionWords(id), query))
        .map((id): PaletteEntry => ({ kind: "section", id, missing: missingRequirement(id, capabilities), key: `section:${id}`, icon: sections[id].icon }))
    : [];
  const appEntries = (["serverList", "settings"] as const)
    .filter((id) => matchesQuery(Object.values(dictionaries).map((messages) => messages.palette[id]).join(" "), query))
    .map((id): PaletteEntry => ({ kind: "app", id, key: `app:${id}`, icon: id === "settings" ? "settings" : "stack" }));
  const groups: PaletteGroup[] = [
    { id: "servers", entries: serverEntries },
    { id: "sections", entries: sectionEntries },
    { id: "app", entries: appEntries },
  ];
  return groups.filter((group) => group.entries.length > 0);
}
