/** Из чего выбирают в окне перехода: ключи компьютера, ключи агента и новый ключ. */
import type { AgentKeyChoice, LoginKeyChoice, LoginKeyFile } from "@/shared/api/models";

/** Выбор «создать новый ключ». */
export const newKey = "new";

/** Ключ, который можно выбрать, или причина, по которой нельзя. */
export type KeyOption =
  | { id: string; kind: "file"; name: string; algorithm: string; fingerprint: string; usable: boolean; file: LoginKeyFile }
  | { id: string; kind: "agent"; name: string; algorithm: string; fingerprint: string; usable: boolean; key: AgentKeyChoice };

/** Имя, под которым ключ из файла стоит в выборе. */
export const fileId = (path: string): string => `file:${path}`;

/** Нужно ли для ключа из файла поле фразы. */
export function asksPhrase({ state }: LoginKeyFile): boolean {
  return state === "needsPhrase" || state === "phraseUnknown";
}

/**
 * Ключи по порядку: сначала файлы. Ключ агента, который есть и файлом, показан
 * один раз — файлом: агент после перезагрузки его забудет. Но если к файлу нужна
 * фраза, остаются оба: у агента он уже открыт.
 */
export function keyOptions(files: readonly LoginKeyFile[], agentKeys: readonly AgentKeyChoice[]): KeyOption[] {
  const open = new Set(files.filter(({ state }) => state === "ready" || state === "phraseSaved").map(({ fingerprint }) => fingerprint));
  return [
    ...files.map((file): KeyOption => ({
      id: fileId(file.path), kind: "file", name: file.name, algorithm: file.algorithm ?? "", fingerprint: file.fingerprint ?? "",
      usable: file.state !== "noPublicHalf" && file.state !== "oldFormat", file,
    })),
    ...agentKeys.filter(({ fingerprint }) => !open.has(fingerprint)).map((key): KeyOption => ({
      id: `agent:${key.publicKey}`, kind: "agent", name: key.name, algorithm: key.algorithm, fingerprint: key.fingerprint, usable: key.usage === "usable", key,
    })),
  ];
}

/** Что отправить бэкенду. Пустая фраза значит, что её не ввели: сохранённую он найдёт сам. */
export function choiceOf(option: KeyOption, phrase: string): LoginKeyChoice {
  if (option.kind === "agent") return { kind: "agent", publicKey: option.key.publicKey };
  return { kind: "file", path: option.file.path, phrase: asksPhrase(option.file) && phrase ? phrase : null };
}
