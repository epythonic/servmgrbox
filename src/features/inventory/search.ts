/**
 * Поиск сервера по всему, что о нём известно: имени и адресу, карточке, заметкам
 * и описи. Один и тот же для списка серверов и палитры. К серверам не обращается.
 */
import type { InventoryPart, InventoryRecord, ServerCard, ServerProfile } from "@/shared/api/models";
import { swapLayout } from "@/shared/lib/keyboard-layout";

/** Все части описи в том порядке, в котором их читают и показывают. */
export const inventoryParts = ["system", "sites", "containers", "services", "ports"] as const satisfies readonly InventoryPart[];

/** Чем оказалось совпадение: часть описи, поле карточки или заметка. */
export type HitKind = "site" | "container" | "service" | "port" | "system" | "notes" | Exclude<keyof ServerCard, "backupCheckedOn">;

/** Совпадение, которое показывают под сервером. Все тексты пришли от сервера или пользователя. */
export interface InventoryHit {
  kind: HitKind;
  text: string;
  /** Откуда домен, из какого образа контейнер, чей порт; пусто, если сказать нечего. */
  detail: string;
  /** Когда прочитано, `Date.now()`; у карточки и заметок времени нет. */
  readAt: number | null;
}

/** Запись, по которой ищут. */
interface Entry {
  hit: InventoryHit;
  /** Текст строчными буквами. */
  words: string;
  /** Номер порта: он сравнивается целиком, `80/tcp` не находит `8080/tcp`. */
  port: number | null;
}

/** Сервер, подготовленный к поиску. */
export interface ServerIndex {
  /** Имя, адрес, пользователь, группа и метки: совпадение с ними пояснять не нужно. */
  identity: string;
  entries: readonly Entry[];
}

/** Имена веб-серверов и Traefik одинаковы на любом языке. */
const sources = { nginx: "nginx", apache: "Apache" } as const;

/** Записи одной части описи. */
function entriesOf({ content, readAt }: InventoryRecord): Entry[] {
  /** Собирает запись; искать можно и по пояснению. */
  const entry = (kind: HitKind, text: string, detail = "", port: number | null = null, time = readAt): Entry => ({ hit: { kind, text, detail, readAt: time }, words: `${text} ${detail}`.toLowerCase(), port });
  switch (content?.part) {
    case "system": return [content.distro, content.architecture].flatMap((text) => (text ? [entry("system", text)] : []));
    case "sites": return content.items.map(({ name, server }) => entry("site", name, sources[server]));
    case "containers": return (content.items ?? []).flatMap(({ name, image, project, sites }) => [
      ...sites.map((site) => entry("site", site, `Traefik · ${name}`)),
      entry("container", name, [image, project].filter(Boolean).join(" · ")),
    ]);
    case "services": return (content.items ?? []).map(({ name }) => entry("service", name));
    case "ports": return content.items.map(({ port, protocol, address, program, unit, programReadAt }) => entry("port", `${port}/${protocol}`, [...new Set([program, unit, address])].filter(Boolean).join(" · "), port, programReadAt ?? readAt));
    case undefined: return [];
  }
}

/** Готовит сервер к поиску: на полусотне серверов набегают десятки тысяч записей. */
export function indexServer(server: ServerProfile, records: readonly InventoryRecord[]): ServerIndex {
  /** Запись, которую сделал пользователь. */
  const own = (kind: HitKind, text: string): Entry[] => (text.trim() ? [{ hit: { kind, text: text.trim(), detail: "", readAt: null }, words: text.toLowerCase(), port: null }] : []);
  const { responsible, hosting, backupPlace, caution } = server.card;
  return {
    identity: [server.name, server.host, server.username, server.groupName ?? "", ...server.tags].join(" ").toLowerCase(),
    entries: [
      ...inventoryParts.flatMap((part) => records.filter((record) => record.part === part).flatMap(entriesOf)),
      ...own("responsible", responsible),
      ...own("hosting", hosting),
      ...own("backupPlace", backupPlace),
      ...own("caution", caution),
      ...server.notes.split("\n").flatMap((line) => own("notes", line)),
    ],
  };
}

/**
 * Совпадения сервера с запросом; `null` — не подходит. Каждое слово должно
 * найтись, но слова могут стоять в разных местах: `acme postgres` — это группа и
 * служба. Слова, найденные в имени, адресе, группе и метках, совпадений не дают.
 */
export function findIn({ identity, entries }: ServerIndex, query: string): InventoryHit[] | null {
  const found = new Set<Entry>();
  for (const word of query.toLowerCase().split(/\s+/).filter(Boolean)) {
    const swapped = swapLayout(word);
    /** Есть ли слово в тексте, как набрано или в другой раскладке. */
    const inside = (text: string): boolean => text.includes(word) || text.includes(swapped);
    if (inside(identity)) continue;
    const [, number, protocol = ""] = /^(\d{1,5})(?:\/(tcp|udp))?$/u.exec(word) ?? [];
    const matched = entries.filter((entry) => (number !== undefined && entry.port !== null ? entry.port === Number(number) && entry.words.includes(protocol && `/${protocol}`) : inside(entry.words)));
    if (!matched.length) return null;
    for (const entry of matched) found.add(entry);
  }
  return entries.filter((entry) => found.has(entry)).map(({ hit }) => hit);
}

/** Известно ли о сервере всё, что входит в опись: иначе «не найдено» ничего о нём не говорит. */
export function isWhole(records: readonly InventoryRecord[]): boolean {
  return inventoryParts.every((part) => records.some((record) => record.part === part && record.content !== null && record.complete && !record.failure));
}

/** Части, которые от root рассказали бы больше. */
export function partsForRoot(records: readonly InventoryRecord[]): InventoryPart[] {
  return records
    .filter(({ content, asRoot, failure }) => {
      if (failure && failure.gap !== "failed") return true;
      if (asRoot) return false;
      if (content?.part === "sites") return content.unreadFiles > 0;
      return content?.part === "ports" && content.items.some(({ program, unit, engine }) => !program && !unit && !engine);
    })
    .map(({ part }) => part);
}
