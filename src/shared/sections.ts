/**
 * Разделы сервера и дерево, в котором они показаны.
 *
 * Имена разделов сохраняются в базе вместе с вкладками, поэтому
 * переименовывать их нельзя: старая вкладка откроется на «Обзоре».
 */
import type { PackageChange, ServerCapabilities } from "./api/models";
import type { IconName } from "./ui/icon-paths";

/** Чего может не быть на сервере, чтобы раздел работал. */
export type Requirement = "systemd" | "cron" | "packageManager" | "containers";

/** Описание раздела: значок и то, без чего он не открывается. */
interface SectionDefinition {
  icon: IconName;
  needs?: Requirement;
}

/** Все разделы. Порядок показа задаёт `navigation`. */
export const sections = {
  overview: { icon: "dashboard" },
  terminal: { icon: "terminal" },
  processes: { icon: "processes" },
  services: { icon: "services", needs: "systemd" },
  cron: { icon: "cron", needs: "cron" },
  packages: { icon: "packages", needs: "packageManager" },
  maintenance: { icon: "wrench" },
  files: { icon: "folder" },
  disk: { icon: "disk" },
  containers: { icon: "container", needs: "containers" },
  images: { icon: "layers", needs: "containers" },
  volumes: { icon: "drum", needs: "containers" },
  "container-networks": { icon: "network", needs: "containers" },
  compose: { icon: "stack", needs: "containers" },
  sockets: { icon: "network" },
  firewall: { icon: "shield" },
  tunnels: { icon: "tunnel" },
  users: { icon: "users" },
  "ssh-keys": { icon: "key" },
  security: { icon: "download" },
  logs: { icon: "logs" },
  commands: { icon: "terminalSmall" },
} as const satisfies Record<string, SectionDefinition>;

/** Имя раздела. */
export type SectionId = keyof typeof sections;

/** Разделы, которые открывают вкладку нижней панели, а не экран: вкладка сервера на них не встаёт. */
export const tools = ["terminal", "logs"] as const satisfies readonly SectionId[];

/** Раздел нижней панели. */
export type ToolId = (typeof tools)[number];

/** Раздел со своим экраном. */
export type ScreenId = Exclude<SectionId, ToolId>;

/** Открывает ли раздел нижнюю панель. */
export function isTool(section: SectionId): section is ToolId {
  return tools.some((tool) => tool === section);
}

/** Что открыть внутри раздела. Экран называет цель вместе с разделом. */
export type SectionTarget =
  /**
   * Новый терминал с этой командой вместо обычной оболочки. С `once` она
   * закончилась — и всё: заново её запускают там, откуда открыли, где о ней
   * спросят, если нужно.
   */
  | { kind: "terminal"; command: string; title: string; once?: boolean }
  /** Слежение за журналом службы systemd. */
  | { kind: "serviceLogs"; service: string }
  /** Слежение за журналом контейнера. */
  | { kind: "logs"; container: string }
  /** Слежение за журналом проекта Compose; `service` оставляет одну его службу. */
  | { kind: "composeLogs"; project: string; service?: string }
  /** Список контейнеров, в котором уже набран поиск. */
  | { kind: "containers"; query: string }
  /** Список служб, в котором уже набран поиск. */
  | { kind: "services"; query: string }
  /** Список процессов, в котором уже набран поиск. */
  | { kind: "processes"; query: string }
  /** Форма нового локального туннеля, в которой уже названа цель. */
  | { kind: "tunnel"; host: string; port: number }
  /** Папка сервера в разделе «Файлы»; `entry` — имя записи, которую в ней должно быть видно, даже скрытую. */
  | { kind: "folder"; path: string; entry?: string }
  /** Вопрос об изменении пакетов: «Пакеты» сразу просят у сервера план. */
  | { kind: "packageChange"; change: PackageChange };

/** Имя группы разделов. */
export type GroupId = "system" | "storage" | "container-platform" | "network" | "access";

/** Верхний уровень дерева: раздел сам по себе или группа. */
export type NavigationItem =
  | { kind: "section"; id: SectionId }
  | { kind: "group"; id: GroupId; icon: IconName; children: readonly SectionId[] };

/** Дерево разделов сверху вниз. */
export const navigation: readonly NavigationItem[] = [
  { kind: "section", id: "overview" },
  { kind: "section", id: "terminal" },
  { kind: "group", id: "system", icon: "cpu", children: ["processes", "services", "cron", "packages", "maintenance"] },
  { kind: "group", id: "storage", icon: "files", children: ["files", "disk"] },
  { kind: "group", id: "container-platform", icon: "container", children: ["containers", "images", "volumes", "container-networks", "compose"] },
  { kind: "group", id: "network", icon: "network", children: ["sockets", "firewall", "tunnels"] },
  { kind: "group", id: "access", icon: "users", children: ["users", "ssh-keys", "security"] },
  { kind: "section", id: "logs" },
  { kind: "section", id: "commands" },
];

/** Раздел, на котором открывается новая вкладка. */
export const defaultSection: ScreenId = "overview";

/** Отличает имя раздела от любой другой строки. */
export function isSectionId(value: string): value is SectionId {
  return Object.hasOwn(sections, value);
}

/**
 * Проверяет раздел вкладки, прочитанный из базы: его могла записать другая
 * версия. Прежние версии сохраняли на вкладке и разделы нижней панели.
 */
export function isScreenId(value: string): value is ScreenId {
  return isSectionId(value) && !isTool(value);
}

/** Группа, в которой лежит раздел; `null` для раздела верхнего уровня. */
export function groupOf(section: SectionId): GroupId | null {
  for (const item of navigation) {
    if (item.kind === "group" && item.children.includes(section)) return item.id;
  }
  return null;
}

/** Есть ли на сервере то, что нужно разделу. */
const available: Record<Requirement, (capabilities: ServerCapabilities) => boolean> = {
  systemd: (capabilities) => capabilities.systemd,
  cron: (capabilities) => capabilities.cron,
  packageManager: (capabilities) => capabilities.packageManager === "apt-get" || capabilities.packageManager === "apk",
  containers: (capabilities) => capabilities.docker || capabilities.podman,
};

/**
 * Чего не хватает серверу, чтобы открыть раздел; `null`, если раздел доступен
 * или возможности сервера ещё не известны.
 */
export function missingRequirement(section: SectionId, capabilities: ServerCapabilities | null): Requirement | null {
  const definition: SectionDefinition = sections[section];
  if (!capabilities || !definition.needs) return null;
  return available[definition.needs](capabilities) ? null : definition.needs;
}
