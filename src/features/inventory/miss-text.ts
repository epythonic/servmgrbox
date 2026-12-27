/** Слова о том, почему обход не обновил сервер или обновил не всё. */
import type { InventoryRecord } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import { failureParagraphs } from "@/shared/lib/connection-failure";
import type { Miss } from "./sweep";

/** Имя сервера по идентификатору; пусто, если его уже нет. */
export type NameOf = (serverId: string) => string;

/** Причина по абзацам. `serverId` — сервер, о котором речь: промежуточный назван по имени. */
export function missLines(miss: Miss, serverId: string, nameOf: NameOf): string[] {
  const { t } = i18n.global;
  switch (miss.code) {
    case "hostKeyUnknown":
    case "hostKeyChanged":
    case "rejectedBefore":
      return miss.by === serverId ? [t(`inventory.miss.${miss.code}`)] : [t(`inventory.miss.${miss.code}By`, { name: nameOf(miss.by) })];
    case "failed":
      return [...(miss.untried ? [t("inventory.miss.untried", { name: miss.failure.server })] : []), ...failureParagraphs({ kind: "connectionFailed", ...miss.failure, target: miss.untried ? null : miss.failure.target })];
    case "unread":
      return [t("inventory.miss.unread"), ...(miss.detail ? [miss.detail] : [])];
    case "broken":
      return [miss.detail];
    default:
      return [t(`inventory.miss.${miss.code}`)];
  }
}

/** Чего не хватает частично прочитанному серверу, одной строкой. */
export function lackLine(records: readonly InventoryRecord[]): string {
  const { t } = i18n.global;
  return records.map(({ part, failure }) => `${t(`inventory.part.${part}`)}: ${t(`inventory.sweep.lack.${failure?.gap ?? "incomplete"}`)}`).join("; ");
}
