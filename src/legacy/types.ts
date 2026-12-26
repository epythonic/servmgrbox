/** Окна старого кода. Бэкенд об этих типах не знает. */

export type ModalKind = "server" | "security" | "master-password" | "host-key" | "change-password" | "reset-credentials" | null;
export type MasterPasswordPromptMode = "setup" | "unlock";

export type { HostKeyMismatch, HostKeyUnknown } from "../shared/lib/question-gate";
