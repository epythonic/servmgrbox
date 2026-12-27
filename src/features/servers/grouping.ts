/** Порядок и группы в списке серверов. */
import type { ServerProfile } from "@/shared/api/models";
import { matchesQuery } from "@/shared/lib/keyboard-layout";

/** Серверы с общим именем группы; `name` пуст у серверов без группы. */
export interface ServerGroup {
  name: string;
  servers: ServerProfile[];
}

/** Имя группы без лишних и невидимых пробелов: иначе одинаковые на вид группы разошлись бы. */
function cleanGroupName(name: string | undefined): string {
  return name?.normalize("NFKC").replace(/[\u200B-\u200D\uFEFF]/gu, "").trim().replace(/\s+/gu, " ") ?? "";
}

/** Избранные впереди, затем недавние, затем по имени. */
function compareServers(left: ServerProfile, right: ServerProfile): number {
  if (left.favorite !== right.favorite) return left.favorite ? -1 : 1;
  return (right.lastConnectedAt ?? "").localeCompare(left.lastConnectedAt ?? "") || left.name.localeCompare(right.name);
}

/**
 * Находит серверы и делит их на группы. Группа, где сервер стоит раньше других,
 * тоже идёт раньше; серверы без группы — в конце.
 */
export function groupServers(servers: readonly ServerProfile[], query: string): ServerGroup[] {
  const groups = new Map<string, ServerGroup>();
  const found = servers.filter((server) => matchesQuery([server.name, server.host, server.username, server.groupName ?? "", ...server.tags, server.notes, ...Object.values(server.card)].join(" "), query));
  for (const server of found.sort(compareServers)) {
    const name = cleanGroupName(server.groupName);
    const key = name.toLocaleLowerCase();
    const group = groups.get(key) ?? { name, servers: [] };
    group.servers.push(server);
    groups.set(key, group);
  }
  return [...groups.values()].sort((left, right) => Number(!left.name) - Number(!right.name));
}
