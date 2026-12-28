/** Команды перехода сервера с пароля на SSH-ключ. */
import { invoke } from "@tauri-apps/api/core";
import type { LoginKeyChoice, LoginKeyFile, ServerSaveResult, SshdSettings } from "./models";
import { runOperation } from "./operations";

/** Ключи этого компьютера, в том числе те, которыми перейти нельзя. К серверу не обращается. */
export function listLoginKeys(serverId: string): Promise<LoginKeyFile[]> {
  return invoke("list_login_keys", { serverId });
}

/** Создаёт ключ в `~/.ssh`; `null` — пользователь отказался от фразы. */
export function createLoginKey(phrase: string | null): Promise<LoginKeyFile> {
  return invoke("create_login_key", { phrase });
}

/** Этот сервер и все, кто подключается через него: их соединения переход закроет. Ничего не меняет. */
export function serversThrough(serverId: string): Promise<string[]> {
  return invoke("get_server_delete_effect", { serverId });
}

/**
 * Переводит сервер на ключ. Ошибка — вход остался по паролю; отказ пользователя
 * — `OperationCancelledError`, и тогда на сервере ничего не изменилось.
 */
export function switchToKey(serverId: string, key: LoginKeyChoice, settings: SshdSettings | null, subject: string): Promise<ServerSaveResult> {
  return runOperation("switch_to_key", { serverId, key, settings }, { subject });
}
