/** Слова о том, чего серверу не хватает, чтобы открыть раздел. */
import type { ServerCapabilities } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import type { Requirement } from "@/shared/sections";

/** Причина для меню и палитры. Менеджер пакетов, который не подошёл, назван. */
export function missingText(missing: Requirement, capabilities: ServerCapabilities | null): string {
  const { t } = i18n.global;
  if (missing !== "packageManager") return t(`missing.${missing}`);
  const manager = capabilities?.packageManager;
  return manager ? t("missing.packageManager", { manager }) : t("missing.noPackageManager");
}
