/**
 * Сохранённые команды: список лежит на этом компьютере, запуск идёт на сервере
 * как долгая операция, а вывод по ходу приходит событием.
 */
import { listen } from "@tauri-apps/api/event";
import type { Judgement } from "../lib/operation-queue";
import type { CommandOutput, CommandRun, SavedCommand, SavedCommandInput } from "./models";
import { runLocal, runOperation } from "./operations";

/** Команды сервера вместе с общими для всех. */
export function listCommands(serverId: string): Promise<SavedCommand[]> {
  return runLocal("get_saved_commands", { serverId });
}

/** Проверяет и сохраняет команду. */
export function saveCommand(input: SavedCommandInput): Promise<SavedCommand> {
  return runLocal("save_saved_command", { input });
}

/** Удаляет команду. Идущий запуск не прерывается. */
export function deleteCommand(id: string): Promise<void> {
  return runLocal("delete_saved_command", { id });
}

/** Что и как запустить. */
export interface CommandLaunch {
  /** Идентификатор операции: по нему придёт вывод, и по нему команду останавливают. */
  id: string;
  serverId: string;
  /** Имя команды для списка операций. */
  name: string;
  command: string;
  asRoot: boolean;
  /** Как назвать исход в списке операций. */
  judge: (run: CommandRun) => Judgement | null;
}

/** Выполняет команду и отвечает, чем она закончилась. Ошибка значит, что она не запускалась. */
export function runCommand({ id, serverId, name, command, asRoot, judge }: CommandLaunch): Promise<CommandRun> {
  return runOperation<CommandRun>("run_saved_command", { serverId, command, asRoot }, { id, subject: name, judge });
}

/** Строка, которой ту же команду запускает терминал. */
export function terminalCommand(command: string, asRoot: boolean): Promise<string> {
  return runLocal("get_terminal_command", { command, asRoot });
}

/** Сообщает о выводе команд, которые сейчас выполняются. */
export async function onCommandOutput(handler: (output: CommandOutput) => void): Promise<void> {
  await listen<CommandOutput>("command-output", ({ payload }) => { handler(payload); });
}
