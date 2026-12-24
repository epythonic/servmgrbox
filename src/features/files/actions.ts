/**
 * Действия экрана «Файлы», которые меняют сервер: создание, переименование,
 * удаление, права и владелец. Каждое идёт операцией в очереди своего сервера,
 * а после него папка перечитывается, если на неё ещё смотрят.
 *
 * Сервер и пути действие получает в момент, когда пользователь его начал:
 * что бы ни открыли потом, оно относится к ним.
 */
import type { BatchOutcome, FolderEntry } from "@/shared/api/models";
import { reportOutcome, runOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { describeFileFailure } from "@/shared/lib/file-failure";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { childOf } from "@/shared/lib/remote-path";
import { confirmAction, type ConfirmRequest } from "@/shared/ui/confirm";
import { useFiles, type FolderNotice } from "./store";

/** Сколько имён называет вопрос об удалении, прежде чем перейти к счёту. */
const namedInQuestion = 5;

/** Имя записи в кавычках: пробел на краю имени иначе не виден. */
function quoted(name: string): string {
  return `"${name}"`;
}

/** Абзацы объяснения ошибки действия: причина по коду и сообщение сервера как есть. */
export function failureLines(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeFileFailure(error);
  if (!failure.coded) return [failure.detail];
  return [t(failure.key, failure.params), ...(failure.detail ? [`${t("files.failure.detail")}: ${failure.detail}`] : [])];
}

/** Вопрос перед удалением: что удаляется и что из этого следует. */
export function deleteQuestion(entries: readonly FolderEntry[]): ConfirmRequest {
  const { t } = i18n.global;
  const names = entries.slice(0, namedInQuestion).map((entry) => quoted(entry.name)).join(", ");
  const rest = entries.length - namedInQuestion;
  return {
    title: t("files.delete.title"),
    text: [
      rest > 0 ? t("files.delete.more", { names, count: rest }) : t("files.delete.one", { names }),
      ...(entries.some((entry) => entry.kind === "directory") ? [t("files.delete.folders")] : []),
      ...(entries.some((entry) => entry.kind === "symlink") ? [t("files.delete.links")] : []),
      t("files.delete.irreversible"),
    ],
    confirmLabel: t("files.delete.confirm"),
    cancelLabel: t("files.delete.cancel"),
  };
}

/**
 * Итог действия над несколькими путями словами. `null` — действие выполнено
 * над всеми, и сказать нечего. Успех не сообщается, пока хоть один путь
 * остался нетронутым.
 */
export function describeBatch(outcome: BatchOutcome, action: "deleted" | "changed"): FolderNotice | null {
  const { t } = i18n.global;
  const text: string[] = [];
  if (outcome.stopped) {
    text.push(t(`files.outcome.${action}`, { done: outcome.done, total: outcome.total }));
    text.push(t("files.outcome.stopped", { path: outcome.stopped.path }), ...failureLines(outcome.stopped));
    if (action === "deleted") text.push(t("files.outcome.partial"));
  }
  if (outcome.skipped.length) text.push(t("files.outcome.skipped", { names: outcome.skipped.map(quoted).join(", ") }));
  return text.length ? { text, failed: outcome.stopped !== null } : null;
}

/**
 * Показывает итог действия на экране сервера. Неполный итог записывается ещё
 * и в список операций: команда вернула ответ, и без этого список назвал бы
 * её удачной.
 */
function announce(serverId: string, notice: FolderNotice | null): void {
  useFiles().setNotice(serverId, notice);
  if (notice?.failed) reportOutcome({ serverId, message: notice.text.join(" "), failed: true });
}

/**
 * Показывает на экране ошибку действия. В список операций её уже записала
 * очередь; отмена ошибкой не считается.
 */
function announceError(serverId: string, error: unknown): void {
  if (error instanceof OperationCancelledError) return;
  useFiles().setNotice(serverId, { text: failureLines(error), failed: true });
}

/**
 * Ждёт действие. Если его прервали так, что оно могло успеть выполниться,
 * папка перечитывается: на экране иначе осталось бы то, чего на сервере уже
 * нет. Ошибка идёт дальше вызывающему.
 */
async function afterInterrupted<T>(serverId: string, action: Promise<T>): Promise<T> {
  try {
    return await action;
  } catch (error) {
    if (error instanceof OperationCancelledError && error.outcome === "interrupted") await useFiles().refresh(serverId);
    throw error;
  }
}

/**
 * Создаёт папку или пустой файл в папке сервера. Занятое имя и любой другой
 * отказ приходят исключением: форма показывает его и остаётся открытой.
 */
export async function createEntry(serverId: string, folder: string, name: string, kind: "folder" | "file"): Promise<void> {
  const path = childOf(folder, name);
  await afterInterrupted(serverId, runOperation(kind === "folder" ? "create_remote_folder" : "create_remote_file", { serverId, path }, { subject: name }));
  useFiles().setNotice(serverId, null);
  await useFiles().refresh(serverId);
}

/** Меняет имя записи внутри её папки. Отказ приходит исключением, как у `createEntry`. */
export async function renameEntry(serverId: string, entry: FolderEntry, newName: string): Promise<void> {
  await afterInterrupted(serverId, runOperation("rename_remote_path", { serverId, path: entry.path, newName }, { subject: entry.name }));
  useFiles().setNotice(serverId, null);
  await useFiles().refresh(serverId);
}

/**
 * Удаляет записи после подтверждения. Необратимо. Вопрос называет удаляемое;
 * отказ ничего не отправляет. Итог показан на экране, а неполный — и в списке
 * операций.
 */
export async function deleteEntries(serverId: string, entries: readonly FolderEntry[]): Promise<void> {
  if (!entries.length || !(await confirmAction(deleteQuestion(entries)))) return;
  const subject = entries.length === 1 ? entries[0]?.name : String(entries.length);
  try {
    const outcome = await runOperation<BatchOutcome>("delete_remote_paths", { serverId, paths: entries.map((entry) => entry.path) }, { subject });
    announce(serverId, describeBatch(outcome, "deleted"));
  } catch (error) {
    announceError(serverId, error);
  }
  await useFiles().refresh(serverId);
}

/**
 * Меняет права, владельца и группу записей; пустая строка — «не менять».
 * Владелец меняется от root. Отказ до начала (недопустимое значение) приходит
 * исключением: форма показывает его и остаётся открытой.
 */
export async function changeAccess(serverId: string, entries: readonly FolderEntry[], change: { mode: string; owner: string; group: string }): Promise<void> {
  const subject = entries.length === 1 ? entries[0]?.name : String(entries.length);
  const outcome = await afterInterrupted(serverId, runOperation<BatchOutcome>("change_remote_access", { serverId, paths: entries.map((entry) => entry.path), ...change }, { subject }));
  announce(serverId, describeBatch(outcome, "changed"));
  await useFiles().refresh(serverId);
}
