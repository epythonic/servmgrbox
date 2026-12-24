/**
 * Редактор файла сервера: открытая версия, набранный текст и исход
 * сохранения. Состояние хранится по серверам; пока редактор открыт, экран
 * держит замок навигации, так что открыт он бывает только у показанного
 * сервера.
 *
 * Файл на сервере сверяется с версией, которую редактор читал: чужие правки
 * не затираются молча. Чем бы ни кончилось сохранение, кроме «сохранено»,
 * редактор остаётся открытым с набранным текстом.
 */
import { defineStore } from "pinia";
import { shallowRef, watch } from "vue";
import type { LineEnding, RemoteFileContent, RemoteWriteResult } from "@/shared/api/models";
import { reportOutcome, runOperation } from "@/shared/api/operations";
import { isConnected } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { baseName } from "@/shared/lib/remote-path";
import { confirmAction } from "@/shared/ui/confirm";
import { failureLines } from "./actions";
import { useFiles } from "./store";

/** Открытый в редакторе файл. Объект каждый раз новый. */
export interface EditorState {
  path: string;
  /** Текст в поле; концы строк всегда LF. */
  content: string;
  /** Текст, каким он был открыт или сохранён в последний раз. */
  savedContent: string;
  /** Сумма версии, поверх которой пойдёт сохранение; `null` — файла быть не должно. */
  sha256: string | null;
  lineEnding: LineEnding;
  /** Файл изменился на сервере: `current` — его нынешняя сумма, `null` — он удалён. */
  conflict: { current: string | null } | null;
  /** Абзацы о том, чем кончилось сохранение; пусто, если сказать нечего. */
  notice: readonly string[];
  saving: boolean;
}

/** Ячейка чтения файла для редактора: у каждого сервера своя. */
const slotOf = (serverId: string): string => `files-editor:${serverId}`;

/** Что сказать об исходе записи, кроме «сохранено» и конфликта: у них свой показ. */
function outcomeLines(result: RemoteWriteResult, path: string): string[] {
  const { t } = i18n.global;
  switch (result.status) {
    case "saved":
    case "changed":
      return [];
    case "refused":
      return [t("files.editor.refused.title"), t(`files.editor.refused.${result.reason}`), ...(result.message ? [`${t("files.failure.detail")}: ${result.message}`] : [])];
    case "restored":
      return [t("files.editor.restored", { backup: result.backup })];
    case "damaged":
      return [t("files.editor.damaged", { backup: result.backup })];
    case "unknown":
      return [t("files.editor.unknown", { path }), ...(result.message ? [`${t("files.failure.detail")}: ${result.message}`] : [])];
  }
}

export const useEditor = defineStore("files-editor", () => {
  const states = shallowRef<ReadonlyMap<string, EditorState>>(new Map());
  /** Серверы, у которых сейчас открывается файл, и имя этого файла. */
  const opening = shallowRef<ReadonlyMap<string, string>>(new Map());

  /** Редактор сервера; `null`, если он закрыт. */
  function stateOf(serverId: string): EditorState | null {
    return states.value.get(serverId) ?? null;
  }

  /** Записывает редактор сервера или закрывает его (`null`). */
  function set(serverId: string, state: EditorState | null): void {
    const next = new Map(states.value);
    if (state) next.set(serverId, state);
    else next.delete(serverId);
    states.value = next;
  }

  /** Меняет часть состояния открытого редактора. */
  function patch(serverId: string, change: Partial<EditorState>): void {
    const state = stateOf(serverId);
    if (state) set(serverId, { ...state, ...change });
  }

  /** Отмечает, что файл открывается или что открытие закончилось (`null`). */
  function setOpening(serverId: string, name: string | null): void {
    const next = new Map(opening.value);
    if (name === null) next.delete(serverId);
    else next.set(serverId, name);
    opening.value = next;
  }

  /** Имя файла, который сейчас открывается; `null`, если ничего не открывается. */
  function openingOf(serverId: string): string | null {
    return opening.value.get(serverId) ?? null;
  }

  /** Есть ли в редакторе сервера несохранённый текст. */
  function isDirty(serverId: string): boolean {
    const state = stateOf(serverId);
    return state !== null && state.content !== state.savedContent;
  }

  /**
   * Открывает файл в редакторе. Файл, который нельзя сохранить без потерь
   * (двоичный, не UTF-8, со смешанными концами строк, слишком большой), не
   * открывается, и причина показана на экране папки.
   */
  async function open(serverId: string, path: string, replacing = false): Promise<void> {
    if (openingOf(serverId) !== null) return;
    setOpening(serverId, baseName(path));
    try {
      const file = await runOperation<RemoteFileContent>("read_remote_file", { serverId, path }, { slot: slotOf(serverId), subject: baseName(path) });
      if (!isConnected(serverId)) return;
      // Редактор, который перечитывали, за время чтения закрыли: возвращать его незачем.
      if (replacing && stateOf(serverId)?.path !== path) return;
      useFiles().setNotice(serverId, null);
      set(serverId, { path, content: file.content, savedContent: file.content, sha256: file.sha256, lineEnding: file.lineEnding, conflict: null, notice: [], saving: false });
    } catch (error) {
      if (error instanceof OperationCancelledError) return;
      // Открытый редактор заслоняет экран папки: причину показывает он сам.
      if (stateOf(serverId)) patch(serverId, { notice: failureLines(error) });
      else useFiles().setNotice(serverId, { text: failureLines(error), failed: true });
    } finally {
      setOpening(serverId, null);
    }
  }

  /**
   * Запоминает набранный текст. Пока идёт сохранение или перечитывание, текст
   * не меняется: ответ сервера заменил бы набранное без вопроса.
   */
  function type(serverId: string, content: string): void {
    if (!stateOf(serverId)?.saving && openingOf(serverId) === null) patch(serverId, { content });
  }

  /**
   * Сохраняет текст поверх версии `expected`. Исход показан в редакторе, а
   * если редактора уже нет (сеанс закрылся) — в списке операций с именем
   * сервера. После «сохранено» редактор закрывается и папка перечитывается.
   */
  async function write(serverId: string, expected: string | null): Promise<void> {
    const state = stateOf(serverId);
    if (!state || state.saving) return;
    const { path, content, lineEnding } = state;
    patch(serverId, { saving: true, notice: [] });
    let lines: string[] = [];
    let result: RemoteWriteResult | null = null;
    try {
      result = await runOperation<RemoteWriteResult>("write_remote_file", { serverId, path, content, lineEnding, expectedSha256: expected }, { subject: baseName(path) });
      lines = outcomeLines(result, path);
    } catch (error) {
      // «Отменено» здесь означает, что бэкенд ничего не записал: редактор остаётся как был.
      if (!(error instanceof OperationCancelledError)) lines = [i18n.global.t("files.editor.failed"), ...failureLines(error)];
    }
    if (stateOf(serverId)?.path !== path) {
      // Редактора уже нет, но человек должен узнать, что стало с файлом.
      if (lines.length) reportOutcome({ serverId, message: i18n.global.t("files.editor.gone", { path, text: lines.join(" ") }), failed: true });
      return;
    }
    if (result?.status === "saved") {
      set(serverId, null);
      await useFiles().refresh(serverId);
      return;
    }
    patch(serverId, {
      saving: false,
      notice: lines,
      conflict: result?.status === "changed" ? { current: result.current } : stateOf(serverId)?.conflict ?? null,
    });
  }

  /** Сохраняет поверх версии, которую редактор читал. */
  function save(serverId: string): Promise<void> {
    return write(serverId, stateOf(serverId)?.sha256 ?? null);
  }

  /** Сохраняет поверх версии, о которой сервер сообщил при конфликте, а не той, что открывали сначала. */
  function overwrite(serverId: string): Promise<void> {
    const conflict = stateOf(serverId)?.conflict;
    return conflict ? write(serverId, conflict.current) : Promise.resolve();
  }

  /** Спрашивает, отказаться ли от набранного. `true`, если набранного нет или пользователь согласился. */
  async function mayDiscard(serverId: string, reason: "close" | "reload"): Promise<boolean> {
    if (!isDirty(serverId)) return true;
    const { t } = i18n.global;
    return confirmAction({
      title: t("files.editor.discard.title"),
      text: [t(`files.editor.discard.${reason}`)],
      confirmLabel: t("files.editor.discard.confirm"),
      cancelLabel: t("files.editor.discard.cancel"),
    });
  }

  /** Заменяет текст версией с сервера, спросив о набранном. */
  async function reload(serverId: string): Promise<void> {
    const state = stateOf(serverId);
    if (!state || state.saving || !(await mayDiscard(serverId, "reload"))) return;
    await open(serverId, state.path, true);
  }

  /**
   * Закрывает редактор. Пока идёт сохранение, он не закрывается: его итог
   * некому было бы показать. `false` — редактор остался открытым.
   */
  async function close(serverId: string): Promise<boolean> {
    const state = stateOf(serverId);
    if (!state) return true;
    if (state.saving || !(await mayDiscard(serverId, "close"))) return false;
    // Пока пользователь отвечал, могло начаться сохранение.
    if (stateOf(serverId)?.saving) return false;
    set(serverId, null);
    return true;
  }

  // Сеанс закрыт: редактор сервера закрывается вместе с ним.
  watch(
    () => [...states.value.keys(), ...opening.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      for (const serverId of closed) {
        set(serverId, null);
        setOpening(serverId, null);
      }
    },
    { flush: "sync" },
  );

  return { stateOf, openingOf, isDirty, open, type, save, overwrite, reload, close };
});
