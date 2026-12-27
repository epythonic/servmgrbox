/** Команды хранилища паролей. Открытых соединений они не касаются. */
import { invoke } from "@tauri-apps/api/core";
import type { CredentialStatus } from "./models";

/** Есть ли хранилище и открыто ли оно. */
export function vaultStatus(): Promise<CredentialStatus> {
  return invoke("get_credential_status");
}

/** Открывает хранилище, а если его ещё нет, назначает ему мастер-пароль. */
export function unlockVault(masterPassword: string): Promise<CredentialStatus> {
  return invoke("unlock_credentials", { masterPassword });
}

/** Говорит, что приложением пользуются: срок до запирания начинается заново. */
export function noteUse(): Promise<void> {
  return invoke("note_use");
}

/** Убирает ключ и секреты из памяти приложения. */
export function lockVault(): Promise<CredentialStatus> {
  return invoke("lock_credentials");
}

/** Перешифровывает хранилище новым мастер-паролем. */
export function changeMasterPassword(currentPassword: string, newPassword: string): Promise<CredentialStatus> {
  return invoke("change_master_password", { currentPassword, newPassword });
}

/** Удаляет все сохранённые секреты. Согласие спрашивает тот, кто вызывает. */
export function resetVault(): Promise<CredentialStatus> {
  return invoke("reset_credentials");
}
