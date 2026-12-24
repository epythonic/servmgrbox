/**
 * Загрузка на сервер и скачивание с него. Каждая передача — операция в общей
 * очереди: несколько идут одна за другой, уход с экрана их не останавливает,
 * а ход и отмена каждой — в списке операций каркаса.
 *
 * Сервер и папка назначения запоминаются в момент, когда пользователь начал
 * передачу: файл, до которого очередь дошла позже, не уйдёт туда, что открыто
 * к тому времени.
 */
import { shallowRef } from "vue";
import { pickFiles, pickFolder, pickSaveTarget } from "@/shared/api/local-files";
import type { FolderEntry, TransferProgress } from "@/shared/api/models";
import { reportOutcome, runOperation } from "@/shared/api/operations";
import { platform } from "@/shared/api/window";
import { i18n } from "@/shared/i18n";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { baseName } from "@/shared/lib/remote-path";
import { confirmInTurn } from "@/shared/ui/confirm";
import { failureLines } from "./actions";
import { useFiles } from "./store";

/** Сколько путей называет вопрос о замене, прежде чем перейти к счёту. */
const listedInQuestion = 8;

/** Просьба ввести локальный путь вручную: системное окно выбора не открылось. */
export interface PathPrompt {
  /** Сервер, на экране которого спросили: на другом окно не показывается. */
  serverId: string;
  title: string;
  label: string;
  placeholder: string;
  /** `null` — пользователь отказался. */
  answer: (path: string | null) => void;
}

/** Открытая просьба о локальном пути; окно показывает экран. */
export const pathPrompt = shallowRef<PathPrompt | null>(null);

/** Спрашивает локальный путь текстом и ждёт ответа. */
function askPath(serverId: string, kind: "uploadFile" | "uploadFolder" | "downloadFile" | "downloadFolder"): Promise<string | null> {
  const { t } = i18n.global;
  const folder = kind === "uploadFolder" || kind === "downloadFolder";
  const home = platform === "windows" ? "C:\\Users\\name" : "~";
  const separator = platform === "windows" ? "\\" : "/";
  pathPrompt.value?.answer(null);
  return new Promise((resolve) => {
    pathPrompt.value = {
      serverId,
      title: t(`files.transfer.${kind}Title`),
      label: t(folder ? "files.transfer.localFolder" : "files.transfer.localFile"),
      placeholder: `${home}${separator}Downloads${folder ? "" : `${separator}archive.tar.gz`}`,
      answer: (path) => {
        pathPrompt.value = null;
        resolve(path?.trim() ? path.trim() : null);
      },
    };
  });
}

/**
 * Выбирает локальные пути системным окном, а если оно не открылось — просит
 * путь текстом. `null` — пользователь ничего не выбрал.
 */
async function choose<T>(serverId: string, pick: () => Promise<T | null>, kind: Parameters<typeof askPath>[1], fromText: (path: string) => T): Promise<T | null> {
  try {
    return await pick();
  } catch {
    const typed = await askPath(serverId, kind);
    return typed === null ? null : fromText(typed);
  }
}

/** Ошибка «такие файлы на сервере уже есть»: пути и их общее число. */
function conflictOf(error: unknown): { paths: string[]; count: number } | null {
  if (typeof error !== "object" || error === null || !("kind" in error) || error.kind !== "uploadConflict") return null;
  const paths = "paths" in error && Array.isArray(error.paths) ? error.paths.filter((path): path is string => typeof path === "string") : [];
  const count = "count" in error && typeof error.count === "number" ? error.count : paths.length;
  return { paths, count };
}

/**
 * Загружает один файл или папку в папку сервера. Совпадающие имена — вопрос
 * о замене, заданный в свою очередь и только пока на эту папку смотрят; иначе
 * ничего не загружается, а исход записан в список операций.
 */
async function uploadOne(serverId: string, folder: string, localPath: string): Promise<void> {
  const { t } = i18n.global;
  const files = useFiles();
  const name = baseName(localPath);
  const here = (): boolean => files.shows(serverId, folder);
  /** Вопрос «заменить?» — не неудача: пока на него не ответили, итога у загрузки нет. */
  const upload = (overwrite: boolean): Promise<TransferProgress> => runOperation<TransferProgress>(
    "upload_path",
    { serverId, localPath, remotePath: folder, overwrite },
    { subject: name, expects: overwrite ? undefined : (error) => conflictOf(error) !== null },
  );
  /** Итог прерванной или неудачной загрузки уже в списке операций; здесь только то, что нужно экрану. */
  const failed = async (error: unknown): Promise<void> => {
    if (!here()) return;
    if (!(error instanceof OperationCancelledError)) files.setNotice(serverId, { text: failureLines(error), failed: true });
    else if (error.outcome === "interrupted") {
      // Часть файлов папки могла быть уже записана.
      files.setNotice(serverId, { text: [t("files.transfer.cancelled")], failed: false });
      await files.refresh(serverId);
    }
  };
  try {
    await upload(false);
    if (here()) await files.refresh(serverId);
  } catch (error) {
    const conflict = conflictOf(error);
    if (!conflict) {
      await failed(error);
      return;
    }
    const rest = conflict.count - Math.min(conflict.paths.length, listedInQuestion);
    let asked = false;
    const agreed = await confirmInTurn({
      title: t("files.transfer.replaceTitle"),
      text: [
        t("files.transfer.replaceText", { path: folder, count: conflict.count }, conflict.count),
        ...conflict.paths.slice(0, listedInQuestion),
        ...(rest > 0 ? [t("files.transfer.replaceMore", { count: rest })] : []),
      ],
      confirmLabel: t("files.transfer.replace"),
      cancelLabel: t("files.transfer.keep"),
    }, () => (asked = here()));
    if (agreed && here()) {
      try {
        await upload(true);
        if (here()) await files.refresh(serverId);
      } catch (retryError) {
        await failed(retryError);
      }
    } else if (!asked) {
      // Спросить было уже некого: исход называет сервер, к которому относится.
      reportOutcome({ serverId, message: t("files.transfer.notUploaded", { name, path: folder, count: conflict.count }), failed: true });
    }
  }
}

/** Ставит в очередь загрузку локальных файлов и папок в папку сервера. */
export function uploadPaths(serverId: string, folder: string, localPaths: readonly string[]): void {
  for (const localPath of localPaths) void uploadOne(serverId, folder, localPath);
}

/** Спрашивает, что загрузить, и ставит загрузку в очередь. Назначение запоминается до окна выбора. */
export async function chooseAndUpload(serverId: string, folder: string, kind: "files" | "folder"): Promise<void> {
  const picked = kind === "files"
    ? await choose(serverId, pickFiles, "uploadFile", (path) => [path])
    : await choose(serverId, async () => { const path = await pickFolder(); return path === null ? null : [path]; }, "uploadFolder", (path) => [path]);
  if (picked) uploadPaths(serverId, folder, picked);
}

/** Соединяет локальную папку и имя разделителем этой системы. */
function localChild(folder: string, name: string): string {
  const separator = platform === "windows" ? "\\" : "/";
  return folder.endsWith("/") || folder.endsWith("\\") ? `${folder}${name}` : `${folder}${separator}${name}`;
}

/**
 * Скачивает выбранные записи. Одна запись — окно «сохранить как» для файла
 * или выбор папки для папки; несколько — одна локальная папка на все. Каждая
 * запись — своя передача. Существующее локальное назначение бэкенд не
 * заменяет: такая передача кончается ошибкой, остальные идут дальше.
 */
export async function downloadEntries(serverId: string, entries: readonly FolderEntry[]): Promise<void> {
  const files = useFiles();
  const [single] = entries;
  if (!single) return;
  const isFolder = (entry: FolderEntry): boolean => entry.kind === "directory" || entry.link?.end === "directory";
  /** Локальное назначение записи: для папки — каталог, в котором она появится. */
  let targetOf: (entry: FolderEntry) => string;
  if (entries.length === 1 && !isFolder(single)) {
    const target = await choose(serverId, () => pickSaveTarget(single.name), "downloadFile", (path) => path);
    if (target === null) return;
    targetOf = () => target;
  } else {
    const folder = await choose(serverId, pickFolder, "downloadFolder", (path) => path);
    if (folder === null) return;
    targetOf = (entry) => (isFolder(entry) ? folder : localChild(folder, entry.name));
  }
  for (const entry of entries) {
    void runOperation<TransferProgress>("download_path", { serverId, remotePath: entry.path, localPath: targetOf(entry) }, { subject: entry.name }).catch((error: unknown) => {
      // Неудача уже в списке операций; на экране она нужна, только пока на эту папку смотрят.
      if (!(error instanceof OperationCancelledError) && files.shows(serverId, files.stateOf(serverId).path)) files.setNotice(serverId, { text: failureLines(error), failed: true });
    });
  }
}
