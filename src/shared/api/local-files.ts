/**
 * Локальные файлы пользователя: системные окна выбора и перетаскивание в окно
 * приложения. Интерфейс получает только пути; читает и пишет файлы бэкенд.
 */
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";

/** Приводит ответ окна выбора к списку путей; `null` — пользователь закрыл окно. */
function pathsOf(picked: string | string[] | null): string[] | null {
  if (picked === null) return null;
  return Array.isArray(picked) ? picked : [picked];
}

/**
 * Окно выбора файлов для загрузки. `null` — пользователь ничего не выбрал.
 * Отклоняется, если система не смогла показать окно.
 */
export async function pickFiles(): Promise<string[] | null> {
  return pathsOf(await open({ multiple: true, directory: false }));
}

/** Окно выбора одного файла. `null` — пользователь ничего не выбрал. */
export async function pickFile(): Promise<string | null> {
  return pathsOf(await open({ multiple: false, directory: false }))?.[0] ?? null;
}

/** Окно выбора одной локальной папки. `null` — пользователь ничего не выбрал. */
export async function pickFolder(): Promise<string | null> {
  return pathsOf(await open({ multiple: false, directory: true }))?.[0] ?? null;
}

/**
 * Окно «сохранить как» для скачиваемого файла. О замене существующего файла
 * спрашивает система; `null` — пользователь закрыл окно.
 */
export function pickSaveTarget(defaultName: string): Promise<string | null> {
  return save({ defaultPath: defaultName });
}

/**
 * Сообщает о файлах и папках, которые пользователь перетащил в окно.
 * Возвращает функцию, которая прекращает слушать.
 */
export function onFilesDropped(handler: (paths: string[]) => void): Promise<() => void> {
  return listen<{ paths?: string[] }>("tauri://drag-drop", (event) => {
    const paths = event.payload.paths ?? [];
    if (paths.length) handler(paths);
  });
}
