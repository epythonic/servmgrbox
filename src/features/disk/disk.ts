/**
 * Расчёты «Места на диске»: дерево папок из измерения, замена его части после
 * повторного измерения, сверка найденного с занятым. Чистые функции без Vue и
 * бэкенда. Чего измерение не узнало, остаётся `null`, а не нулём.
 */
import type { DiskEntry, DiskEntryKind, DiskMeasurement, FileSystem } from "@/shared/api/models";
import { parentOf } from "@/shared/lib/remote-path";

/** Как часто перечитываются диски, пока экран на странице. Папки сами не измеряются никогда. */
export const refreshPeriodMs = 30_000;
/** Сколько строк показывать сразу и добавлять по просьбе. */
export const pageSize = 200;
/** Сколько больших файлов показывать. */
export const mostFiles = 200;
/** Разница меньше этой доли занятого — погрешность: числа сняты в разное время. */
const tolerance = 0.01;

/** Что показано под результатом измерения. */
export const diskTabs = ["folders", "files", "held"] as const;
export type DiskTab = (typeof diskTabs)[number];

/** Измерение и время каждой его части. */
export interface Measured {
  result: DiskMeasurement;
  /** Когда измерена вся папка, `Date.now()`. */
  at: number;
  /** Папки внутри, измеренные заново, и когда. */
  refreshed: ReadonlyMap<string, number>;
}

/** Строка папки. */
export interface FolderRow {
  key: string;
  /** Имя записи; у остатка и у имени с переводом строки его пишет компонент. */
  name: string;
  /** Путь; `null`, если открыть запись нельзя. */
  path: string | null;
  /** `rest` — всё, что в список не вошло, `unnamed` — имя с переводом строки. */
  kind: DiskEntryKind | "rest" | "unnamed";
  /** Занятое место; `null` — папка измерена не целиком. */
  bytes: number | null;
  /** Доля папки, в которой она лежит, от 0 до 1; `null`, если размер неизвестен. */
  share: number | null;
  /** Секунды эпохи Unix. */
  modifiedAt: number | null;
  /** Длина файла, если она заметно больше занятого места. */
  sparseLength: number | null;
}

/** Измерение, разложенное по папкам. */
export interface Tree {
  /** Записи каждой папки. */
  children: ReadonlyMap<string, readonly DiskEntry[]>;
  /** Размеры измеренных целиком. */
  sizes: ReadonlyMap<string, number>;
  /** Папки, измеренные не целиком: их содержимое известно, а размер нет. */
  partly: ReadonlySet<string>;
}

/** Имя записи: всё после последней черты. Обратная черта на сервере — часть имени. */
export function nameOf(path: string): string {
  return path === "/" ? "/" : path.slice(path.lastIndexOf("/") + 1);
}

/**
 * Знает ли приложение путь точно. Имя не в UTF-8 приходит с заменёнными знаками:
 * по такому пути сервер ничего не найдёт, хотя запись на месте.
 */
export function isExact(path: string): boolean {
  return !path.includes("\uFFFD");
}

/** Лежит ли путь внутри папки. */
function isInside(path: string, folder: string): boolean {
  return path !== folder && path.startsWith(folder === "/" ? "/" : `${folder}/`);
}

/**
 * Раскладывает измерение по папкам. У прерванного обхода нет папок, которые он
 * не закончил, хотя их содержимое есть: они добавляются без размера.
 */
export function treeOf({ folder, entries }: DiskMeasurement): Tree {
  const sizes = new Map(entries.map((entry) => [entry.path, entry.bytes]));
  const children = new Map<string, DiskEntry[]>();
  const partly = new Set<string>();
  /** Кладёт запись в её папку. */
  const place = (entry: DiskEntry): void => {
    const parent = parentOf(entry.path);
    const list = children.get(parent);
    if (list) list.push(entry);
    else children.set(parent, [entry]);
  };
  for (const entry of entries) {
    if (entry.path === folder) continue;
    place(entry);
    for (let above = parentOf(entry.path); !sizes.has(above) && !partly.has(above); above = parentOf(above)) {
      partly.add(above);
      if (above === folder) break;
      place({ path: above, bytes: 0, kind: "folder", modifiedAt: null, lengthBytes: null });
    }
  }
  return { children, sizes, partly };
}

/** Строки папки: сначала измеренные не целиком, за ними от больших к меньшим, в конце остаток. */
export function rowsIn(tree: Tree, { unnamed }: DiskMeasurement, folder: string): FolderRow[] {
  const whole = tree.sizes.get(folder) ?? null;
  /** Доля записи в папке. */
  const shareOf = (bytes: number | null): number | null => (bytes === null || !whole ? null : bytes / whole);
  const rows = (tree.children.get(folder) ?? []).map((entry): FolderRow => {
    const bytes = tree.partly.has(entry.path) ? null : entry.bytes;
    const sparse = entry.kind === "file" && entry.lengthBytes !== null && entry.lengthBytes > entry.bytes * 1.5;
    return { key: entry.path, name: nameOf(entry.path), path: isExact(entry.path) ? entry.path : null, kind: entry.kind, bytes, share: shareOf(bytes), modifiedAt: entry.modifiedAt, sparseLength: sparse ? entry.lengthBytes : null };
  });
  for (const { folder: home, beginning, bytes } of unnamed) {
    if (home !== folder) continue;
    rows.push({ key: `${beginning}\n`, name: nameOf(beginning), path: null, kind: "unnamed", bytes, share: shareOf(bytes), modifiedAt: null, sparseLength: null });
  }
  rows.sort((left, right) => (right.bytes ?? Infinity) === (left.bytes ?? Infinity) ? 0 : (right.bytes ?? Infinity) - (left.bytes ?? Infinity));
  // Пока у одной из папок размера нет, остаток включал бы и её.
  const rest = whole === null || rows.some(({ bytes }) => bytes === null) ? 0 : whole - rows.reduce((sum, { bytes }) => sum + (bytes ?? 0), 0);
  if (rest > 0) rows.push({ key: "\n", name: "", path: null, kind: "rest", bytes: rest, share: shareOf(rest), modifiedAt: null, sparseLength: null });
  return rows;
}

/** Самые большие файлы измерения. Ответ сервера уже идёт от больших к меньшим. */
export function largestFiles({ entries }: DiskMeasurement): DiskEntry[] {
  return entries.filter(({ kind }) => kind === "file").sort((left, right) => right.bytes - left.bytes).slice(0, mostFiles);
}

/**
 * Вставляет в измерение заново измеренную папку `folder`; `null` — её больше нет.
 * Размеры папок над ней меняются на ту же разницу. Удерживаемые файлы сервер
 * прочитал заново целиком.
 */
export function withPart(measured: Measured, folder: string, part: DiskMeasurement | null, at: number): Measured {
  const { result } = measured;
  /** Относится ли путь к измеренной заново папке. */
  const replaced = (path: string): boolean => path === folder || isInside(path, folder);
  const before = result.entries.find(({ path }) => path === folder)?.bytes ?? 0;
  const after = part ? (part.entries.find(({ path }) => path === folder)?.bytes ?? null) : 0;
  const change = after === null ? 0 : after - before;
  const kept = result.entries
    .filter(({ path }) => !replaced(path))
    .map((entry) => (isInside(folder, entry.path) ? { ...entry, bytes: Math.max(0, entry.bytes + change) } : entry));
  // Папка, которую в этот раз измерить не успели, остаётся в дереве через своё содержимое.
  const entries = [...kept, ...(part?.entries ?? [])].sort((left, right) => right.bytes - left.bytes);
  const refreshed = new Map([...measured.refreshed].filter(([path]) => !replaced(path)));
  if (part) refreshed.set(folder, at);
  return {
    ...measured,
    refreshed,
    result: {
      ...result,
      entries,
      unnamed: [...result.unnamed.filter(({ beginning }) => !replaced(beginning)), ...(part?.unnamed ?? [])],
      cut: result.cut || (part?.cut ?? false),
      capped: result.capped || (part?.capped ?? false),
      unread: Math.max(result.unread, part?.unread ?? 0),
      usedBytes: part?.usedBytes ?? result.usedBytes,
      held: part?.held ?? result.held,
    },
  };
}

/** Почему найдено меньше, чем занято. */
export type Reason = "unread" | "container" | "volumes" | "general";

/** Сверка найденного с занятым. */
export interface Account {
  usedBytes: number;
  foundBytes: number;
  /** Держат удалённые файлы этого диска. */
  heldBytes: number;
  /** Занято, но не найдено; меньше нуля — найдено больше, чем занято; ноль — сошлось. */
  gapBytes: number;
  reasons: Reason[];
}

/** Сверяет измерение всего диска с занятым на нём; `null`, если сверять нечего. */
export function accountOf({ whole, cut, usedBytes, entries, folder, held, unread, fileSystem }: DiskMeasurement): Account | null {
  const foundBytes = entries.find(({ path }) => path === folder)?.bytes;
  if (!whole || cut || usedBytes === null || foundBytes === undefined) return null;
  const heldBytes = held.filter(({ mounts }) => mounts.includes(folder)).reduce((sum, { bytes }) => sum + bytes, 0);
  const gap = usedBytes - foundBytes - heldBytes;
  const reasons: Reason[] = [
    ...(unread ? ["unread" as const] : []),
    ...(fileSystem === "overlay" ? ["container" as const] : []),
    ...(fileSystem === "btrfs" ? ["volumes" as const] : []),
    "general",
  ];
  return { usedBytes, foundBytes, heldBytes, gapBytes: Math.abs(gap) < usedBytes * tolerance ? 0 : gap, reasons };
}

/** Места, где подключена файловая система: любое из них можно измерить. */
export function placesOf({ mount, otherMounts }: FileSystem): string[] {
  return [mount, ...otherMounts];
}
