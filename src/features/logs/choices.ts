/** Из чего выбрать журнал: службы, контейнеры, проекты Compose и файлы сервера. */
import { readLogFiles } from "@/shared/api/logs";
import type { ComposeList, Container, LogSource, ResourceList, ServiceList } from "@/shared/api/models";
import { runOperation } from "@/shared/api/operations";
import type { Formatters } from "@/shared/i18n/format";
import { sourceName } from "./sources";

/** Один журнал в списке выбора. */
export interface Choice {
  source: LogSource;
  /** Пояснение: описание службы, образ контейнера, размер и время файла. */
  detail: string;
  /** Файл, который пользователь соединения сам не прочитает. */
  closed: boolean;
}

/** Что можно выбрать и всё ли показано. */
export interface Choices {
  items: Choice[];
  /** Есть журналы, которых в списке нет: их больше предела или их папки закрыты. */
  incomplete: boolean;
}

/** Вид источника, который выбирают из списка. */
export type ListedKind = Exclude<LogSource["kind"], "system">;

/** Ячейка, в которой читается список: новый выбор вида отменяет чтение прежнего. */
export const choiceSlot = (serverId: string): string => `log-choice:${serverId}`;

/** Читает список журналов этого вида. */
export async function readChoices(serverId: string, kind: ListedKind, format: Formatters): Promise<Choices> {
  const slot = choiceSlot(serverId);
  const options = { slot, background: true };
  if (kind === "service") {
    const { units, truncated } = await runOperation<ServiceList>("list_services", { serverId, keep: [] }, options);
    return { items: units.map(({ name, description }) => ({ source: { kind, name }, detail: description ?? "", closed: false })), incomplete: truncated };
  }
  if (kind === "container") {
    const { items, truncated } = await runOperation<ResourceList<Container>>("list_containers", { serverId }, options);
    return { items: items.map(({ name, image }) => ({ source: { kind, name }, detail: image, closed: false })), incomplete: truncated };
  }
  if (kind === "compose") {
    const { projects } = await runOperation<ComposeList>("list_compose_projects", { serverId }, options);
    const items = projects.flatMap(({ name, directory, services }): Choice[] => [
      { source: { kind, project: name, service: null }, detail: directory ?? "", closed: false },
      ...services.map((service): Choice => ({ source: { kind, project: name, service: service.name }, detail: "", closed: false })),
    ]);
    return { items, incomplete: false };
  }
  const { files, closedFolders, truncated } = await readLogFiles(serverId, slot);
  const items = files.map(({ path, size, modified, readable }) => ({
    source: { kind, path, container: null },
    detail: `${format.bytes(size)} · ${format.dateTime(modified * 1000)}`,
    closed: !readable,
  }));
  return { items, incomplete: closedFolders || truncated };
}

/** Журналы, в имени или пояснении которых есть набранное. */
export function filterChoices(items: readonly Choice[], query: string): Choice[] {
  const wanted = query.trim().toLowerCase();
  return items.filter(({ source, detail }) => `${sourceName(source)} ${detail}`.toLowerCase().includes(wanted));
}

/**
 * Журнал, который пользователь назвал: имя набрано целиком или подходит только
 * один. Точное имя важнее: `web` не должно ждать, пока исчезнет `web-2`. У службы
 * окончание `.service` можно не набирать.
 */
export function meantChoice(found: readonly Choice[], query: string): Choice | null {
  const wanted = query.trim();
  const exact = found.find(({ source }) => [wanted, `${wanted}.service`].includes(sourceName(source)));
  return exact ?? (found.length === 1 ? found[0] ?? null : null);
}
