/** Что находит палитра. Она только переводит на другой экран и ничего не меняет на сервере. */
import type { InventoryHit } from "@/features/inventory/search";
import type { ServerCapabilities, ServerProfile } from "@/shared/api/models";
import { dictionaries } from "@/shared/i18n";
import { sectionWords } from "@/shared/i18n/section-words";
import { matchesQuery } from "@/shared/lib/keyboard-layout";
import { missingRequirement, navigation, sections, type Requirement, type SectionId } from "@/shared/sections";
import type { IconName } from "@/shared/ui/icon-paths";

/** Строки палитры о самом приложении и их значки. */
const appEntries = { serverList: "stack", settings: "settings", help: "help" } as const satisfies Record<string, IconName>;

/** Имя строки о приложении. */
type AppEntryId = keyof typeof appEntries;

/** Куда ведёт строка палитры. */
export type PaletteTarget =
  /** `hits` — что совпало, если сервер найден не по имени, адресу, группе или метке. */
  | { kind: "server"; server: ServerProfile; hits: readonly InventoryHit[] }
  | { kind: "section"; id: SectionId; missing: Requirement | null }
  | { kind: "app"; id: AppEntryId };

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
  /** Совпадения сервера с запросом; `null` — не подходит. */
  find: (server: ServerProfile, query: string) => InventoryHit[] | null;
}

/** Сколько серверов предлагать, пока ничего не набрано. */
const suggestedServers = 5;

/** Собирает строки палитры для запроса. Пустые группы не возвращаются. */
export function searchPalette(query: string, { servers, current, capabilities, find }: PaletteContext): PaletteGroup[] {
  const found = query.trim()
    ? servers.flatMap((server) => {
        const hits = find(server, query);
        return hits ? [{ server, hits }] : [];
      })
    : servers.filter(({ id }) => id !== current?.id).slice(0, suggestedServers).map((server) => ({ server, hits: [] }));
  const serverEntries = found.map(({ server, hits }): PaletteEntry => ({ kind: "server", server, hits, key: `server:${server.id}`, icon: "stack" }));
  const sectionEntries = current
    ? navigation
        .flatMap((item) => (item.kind === "group" ? [...item.children] : [item.id]))
        .filter((id) => matchesQuery(sectionWords(id), query))
        .map((id): PaletteEntry => ({ kind: "section", id, missing: missingRequirement(id, capabilities), key: `section:${id}`, icon: sections[id].icon }))
    : [];
  const about = (["serverList", "settings", "help"] as const)
    .filter((id) => matchesQuery(Object.values(dictionaries).map((messages) => messages.palette[id]).join(" "), query))
    .map((id): PaletteEntry => ({ kind: "app", id, key: `app:${id}`, icon: appEntries[id] }));
  const groups: PaletteGroup[] = [
    { id: "servers", entries: serverEntries },
    { id: "sections", entries: sectionEntries },
    { id: "app", entries: about },
  ];
  return groups.filter((group) => group.entries.length > 0);
}
