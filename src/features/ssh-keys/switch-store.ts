/**
 * Окно перехода на SSH-ключ: для какого сервера оно открыто. Открывают его и
 * раздел ключей, и меню сервера, а рисует каркас: переход закрывает соединения.
 */
import { defineStore } from "pinia";
import { ref } from "vue";

export const useKeySwitch = defineStore("key-switch", () => {
  /** Сервер, который переводят; `null` — окна нет. */
  const serverId = ref<string | null>(null);

  /** Открывает окно. Подключиться к серверу нужно раньше. */
  function open(id: string): void {
    serverId.value = id;
  }

  /** Закрывает окно. */
  function close(): void {
    serverId.value = null;
  }

  return { serverId, open, close };
});
