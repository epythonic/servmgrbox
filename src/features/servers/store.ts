/**
 * Сохранённые серверы и открытая форма сервера. Список читает бэкенд один раз
 * при запуске; дальше его меняют только сохранение и удаление, поэтому их итог
 * вносится сюда без нового чтения.
 */
import { defineStore } from "pinia";
import { ref, shallowRef, watch } from "vue";
import type { ServerProfile } from "@/shared/api/models";
import { listServers } from "@/shared/api/servers";
import { useAgentLogins } from "@/shared/lib/agent-logins";
import type { LoginCorrection } from "@/shared/lib/login-advice";
import { routeTo } from "./server-form";

/** С чем открыта форма: новый сервер, правка или копия. `correction` — что в ней собираются исправить. */
export type ServerFormRequest = { kind: "new" } | { kind: "edit" | "copy"; server: ServerProfile; correction?: LoginCorrection };

export const useServers = defineStore("servers", () => {
  const list = shallowRef<readonly ServerProfile[]>([]);
  /** Список прочитан; до этого пустой список не значит, что серверов нет. */
  const ready = ref(false);
  /** Почему список не прочитан. */
  const failure = shallowRef<unknown>(null);
  /** Открытая форма; `null`, если её нет. */
  const form = shallowRef<ServerFormRequest | null>(null);

  // Агент нужен и тому, кто сам входит по паролю, но подключается через сервер с агентом.
  const agentLogins = useAgentLogins();
  watch(list, (servers) => {
    agentLogins.servers = new Set(servers.filter(({ id }) => routeTo(servers, id).some(({ authMethod }) => authMethod === "agent")).map(({ id }) => id));
  }, { flush: "sync" });

  /** Читает список. Сбой остаётся в `failure`, а прочитанное раньше — на месте. */
  async function load(): Promise<void> {
    failure.value = null;
    try {
      list.value = await listServers();
      ready.value = true;
    } catch (error) {
      failure.value = error;
    }
  }

  /** Сервер по идентификатору; `null`, если его нет. */
  function find(serverId: string | null | undefined): ServerProfile | null {
    return list.value.find((server) => server.id === serverId) ?? null;
  }

  /** Имя сервера для сообщений; если его уже удалили — идентификатор. */
  function nameOf(serverId: string): string {
    return find(serverId)?.name ?? serverId;
  }

  /** Вносит сохранённый сервер: избранные впереди, дальше по имени, как в базе. */
  function put(server: ServerProfile): void {
    list.value = [...list.value.filter(({ id }) => id !== server.id), server]
      .sort((left, right) => Number(right.favorite) - Number(left.favorite) || left.name.localeCompare(right.name));
  }

  /** Убирает удалённый сервер. Те, кто ходил через него, подключаются теперь напрямую. */
  function drop(serverId: string): void {
    list.value = list.value
      .filter(({ id }) => id !== serverId)
      .map((server) => (server.jumpHostId === serverId ? { ...server, jumpHostId: undefined } : server));
  }

  /** Открывает форму нового сервера. */
  function add(): void {
    form.value = { kind: "new" };
  }

  /** Открывает форму с этим сервером или с его копией, если нужно — сразу на том, что исправляют. Удалённый сервер не открыть. */
  function openForm(kind: "edit" | "copy", serverId: string, correction?: LoginCorrection): void {
    const server = find(serverId);
    if (server) form.value = { kind, server, correction };
  }

  /** Закрывает форму. */
  function closeForm(): void {
    form.value = null;
  }

  return { list, ready, failure, form, load, find, nameOf, put, drop, add, openForm, closeForm };
});
