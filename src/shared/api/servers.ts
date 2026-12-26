/** Команды сохранённых серверов и их источников в `~/.ssh`. К самим серверам они не обращаются. */
import { invoke } from "@tauri-apps/api/core";
import type { AgentKeys, KeyFileCheck, SavedSecrets, ServerDeleteResult, ServerDraft, ServerProfile, ServerSaveResult, SshSources } from "./models";
import { runLocal } from "./operations";

/** Сохранённые серверы. */
export function listServers(): Promise<ServerProfile[]> {
  return invoke("list_servers");
}

/**
 * Сохраняет сервер вместе с секретами или не меняет ничего. Для секрета может
 * спросить мастер-пароль; отказ — `OperationCancelledError`.
 */
export function saveServer(draft: ServerDraft): Promise<ServerSaveResult> {
  return runLocal("save_server", { draft });
}

/** Удаляет сервер; мастер-пароль не нужен. */
export function deleteServer(serverId: string): Promise<ServerDeleteResult> {
  return invoke("delete_server", { serverId });
}

/** У каких серверов сохранение закроет соединения. Ничего не меняет. */
export function serverChangeEffect(draft: ServerDraft): Promise<string[]> {
  return invoke("get_server_change_effect", { draft });
}

/** У каких серверов удаление закроет соединения. Ничего не меняет. */
export function serverDeleteEffect(serverId: string): Promise<string[]> {
  return invoke("get_server_delete_effect", { serverId });
}

/** Какие секреты сервера сохранены; `null` — хранилище заперто, и это неизвестно. */
export function savedSecrets(serverId: string): Promise<SavedSecrets | null> {
  return invoke("get_saved_secrets", { serverId });
}

/** Ключи и записи `~/.ssh/config`. */
export function readSshSources(): Promise<SshSources> {
  return invoke("read_ssh_sources");
}

/** Что за файл указан закрытым ключом. Содержимого в ответе нет. */
export function inspectPrivateKey(path: string): Promise<KeyFileCheck> {
  return invoke("inspect_private_key", { path });
}

/**
 * Ключи агента по этому адресу; пустой адрес — системный агент. `known` — уже
 * выбранный ключ. Агент, который молчит, отвечает через десять секунд отказом.
 */
export function listAgentKeys(path: string, known: string): Promise<AgentKeys> {
  return invoke("list_agent_keys", { path: path || null, known: known || null });
}
