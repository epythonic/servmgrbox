/** Файл со списком серверов: имя файла и слова о том, что в нём не так. */
import type { RefusedListServer, ServerField } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import { dayOf } from "./server-form";

/** Имя, которое окно «сохранить как» предлагает для файла. */
export function listFileName(date: Date): string {
  return `servmgrbox-servers-${dayOf(date)}.servmgrbox`;
}

/** Подписи полей, которые в файле могли остаться пустыми или слишком длинными. */
const fieldNames = {
  name: "servers.form.name",
  host: "servers.form.host",
  username: "servers.form.username",
  keyPath: "servers.key.path",
  agentKey: "servers.agent.key",
  responsible: "servers.card.responsible",
  hosting: "servers.card.hosting",
  backupPlace: "servers.card.backupPlace",
  caution: "servers.card.caution",
} as const satisfies Partial<Record<ServerField, string>>;

/** Есть ли у поля своя подпись. */
function isNamed(field: ServerField | null): field is keyof typeof fieldNames {
  return field !== null && field in fieldNames;
}

/** Почему этот сервер нельзя загрузить. Слова не те, что в форме: исправить поле здесь негде. */
export function refusalOf({ reason, field }: RefusedListServer): string {
  const { t } = i18n.global;
  if (reason === "gone" || reason === "notWritten") return t("servers.file.problem.other");
  if (reason === "empty" || reason === "tooLong") return isNamed(field) ? t(`servers.file.problem.${reason}`, { field: t(fieldNames[field]) }) : t("servers.file.problem.other");
  return t(`servers.file.problem.${reason}`);
}
