/**
 * Сохранённые команды для показа: слова об исходе, поиск, поля формы. К
 * бэкенду не обращается.
 */
import type { CommandOutcome, SavedCommand, SavedCommandInput } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import type { Judgement } from "@/shared/lib/operation-queue";

/** Сигналы, которыми команды убивают чаще всего; номера у всех Linux одни. */
const signals: Readonly<Record<number, string>> = { 1: "HUP", 2: "INT", 3: "QUIT", 6: "ABRT", 9: "KILL", 11: "SEGV", 13: "PIPE", 15: "TERM" };

/** Что обычно значит этот код завершения; пусто, если сказать нечего. */
function codeHint(code: number): string {
  const { t } = i18n.global;
  if (code === 127) return t("commands.outcome.notFound");
  if (code === 126) return t("commands.outcome.notExecutable");
  // Так оболочка передаёт номер сигнала, но таким же кодом команда может закончиться и сама.
  if (code > 128 && code <= 192) return t("commands.outcome.signal", { signal: signals[code - 128] ?? String(code - 128) });
  return "";
}

/** Исход команды словами, по предложению в строке. */
export function outcomeLines(outcome: CommandOutcome): string[] {
  const { t } = i18n.global;
  switch (outcome.status) {
    case "finished": {
      const lines = outcome.exitCode === 0 ? [t("commands.outcome.done")] : [t("commands.outcome.code", { code: String(outcome.exitCode) }), codeHint(outcome.exitCode)];
      if (outcome.background) lines.push(t("commands.outcome.background", { count: outcome.background }, outcome.background));
      return lines.filter(Boolean);
    }
    case "stopped": return [t(outcome.remains ? "commands.outcome.remains" : "commands.outcome.stopped")];
    case "unknown": return [t("commands.outcome.unknown")];
  }
}

/** Закончилась ли команда так, что внимания не требует. */
export function isGood(outcome: CommandOutcome): boolean {
  return outcome.status === "finished" && outcome.exitCode === 0;
}

/** Исход для списка операций; `null` — обычное «выполнено». */
export function judge(outcome: CommandOutcome): Judgement | null {
  if (isGood(outcome)) return null;
  return { outcome: outcome.status === "finished" ? "failed" : "interrupted", message: outcomeLines(outcome).join(" ") };
}

/** Команды, у которых запрос есть в имени или в тексте. */
export function visibleCommands(commands: readonly SavedCommand[], query: string): SavedCommand[] {
  const needle = query.trim().toLowerCase();
  return commands.filter(({ name, command }) => needle === "" || name.toLowerCase().includes(needle) || command.toLowerCase().includes(needle));
}

/** Поля формы. */
export interface CommandDraft {
  id: string | null;
  name: string;
  command: string;
  /** Доступна на всех серверах. */
  everywhere: boolean;
  asRoot: boolean;
  ask: boolean;
}

/** Форма новой команды. */
export const newDraft: CommandDraft = { id: null, name: "", command: "", everywhere: false, asRoot: false, ask: false };

/** Форма сохранённой команды. */
export function draftOf({ id, serverId, name, command, asRoot, ask }: SavedCommand): CommandDraft {
  return { id, name, command, everywhere: serverId === null, asRoot, ask };
}

/** Поля формы для бэкенда. */
export function inputOf(serverId: string, { everywhere, ...fields }: CommandDraft): SavedCommandInput {
  return { ...fields, serverId: everywhere ? null : serverId };
}

/** Вызывает ли текст `sudo` сам: без терминала оно не сможет спросить пароль. */
export function callsSudo(command: string): boolean {
  return /(?:^|[\s;&|(`])sudo\s/u.test(command);
}
