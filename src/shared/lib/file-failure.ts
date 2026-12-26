/**
 * Отказ в действии с файлом сервера в виде, готовом для показа: ключ словаря
 * по коду причины и подробность как есть. Код назначает бэкенд; текст
 * сервера сюда попадает только подробностью.
 */
import type { FileFailure, FileReason } from "../api/models";
import { errorText } from "./error-text";

const reasons: ReadonlySet<string> = new Set<FileReason>([
  "notFound", "permissionDenied", "notDirectory", "exists", "invalidName", "invalidMode", "invalidOwner",
  "protectedPath", "tooLarge", "binary", "notUtf8", "mixedLineEndings", "unsupportedName", "cancelled", "other",
]);

/** Отличает известную причину от той, которую интерфейс назвать не сумеет. */
function isReason(value: unknown): value is FileReason {
  return typeof value === "string" && reasons.has(value);
}

/**
 * Читает значение как отказ в действии с файлом: и ошибку бэкенда, и поле
 * `stopped` итога действия над несколькими путями. `null` — это что-то другое
 * или причина, которой интерфейс не знает.
 */
export function fileFailureOf(value: unknown): FileFailure | null {
  if (typeof value !== "object" || value === null) return null;
  if ("kind" in value && value.kind !== "fileFailed") return null;
  if (!("reason" in value) || !isReason(value.reason)) return null;
  if (!("path" in value) || typeof value.path !== "string") return null;
  const detail = "detail" in value && typeof value.detail === "string" ? value.detail : "";
  return { reason: value.reason, path: value.path, detail };
}

/** Отказ для показа. */
export type FileFailureText =
  | {
    coded: true;
    /** Ключ словаря с названием причины. */
    key: `files.failure.${FileReason}`;
    params: { path: string };
    /** Сообщение сервера без перевода; пусто, если его нет. */
    detail: string;
  }
  /** Причина без кода: её текст показывается как есть. */
  | { coded: false; detail: string };

/** Превращает ошибку действия с файлом в то, что показывает экран. */
export function describeFileFailure(error: unknown): FileFailureText {
  const failure = fileFailureOf(error);
  if (!failure) return { coded: false, detail: errorText(error) };
  return { coded: true, key: `files.failure.${failure.reason}`, params: { path: failure.path }, detail: failure.detail };
}
