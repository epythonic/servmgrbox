/** Текст ошибки, пришедшей из бэкенда или из самого интерфейса. */

/** Достаёт сообщение из `AppError`, `Error` или строки. */
export function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (typeof error === "object" && error !== null && "message" in error && typeof error.message === "string") return error.message;
  return String(error);
}
