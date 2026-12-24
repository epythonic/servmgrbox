/** Сообщение на экране: итог действия абзацами. */
export interface Notice {
  text: readonly string[];
  failed: boolean;
}
