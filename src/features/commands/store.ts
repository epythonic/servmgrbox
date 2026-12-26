/**
 * Команды и их запуски по серверам. Вывод приходит событием по идентификатору
 * операции, поэтому хранилище слушает всегда: команда работает и тогда, когда
 * пользователь смотрит на другой раздел или сервер.
 */
import { defineStore } from "pinia";
import { shallowRef, watch as follow } from "vue";
import { listCommands, onCommandOutput } from "@/shared/api/commands";
import type { CommandOutcome, CommandOutput, SavedCommand } from "@/shared/api/models";
import { isConnected } from "@/shared/api/sessions";
import type { Notice } from "@/shared/lib/notice";
import { addText, noText, plainText, type LiveText } from "@/shared/lib/text-output";

/** Последний запуск команды. */
export interface Run {
  /** Операция, которая его ведёт. */
  id: string;
  /** Что было запущено: сохранённый текст с тех пор мог измениться. */
  command: string;
  asRoot: boolean;
  startedAt: number;
  finishedAt: number | null;
  /** Вывод, пока команда работает. */
  live: LiveText;
  /** Весь сохранённый вывод; `null`, пока команда не закончилась. */
  output: string | null;
  /** Сколько байт отброшено перед ним. */
  dropped: number;
  outcome: CommandOutcome | null;
  /** Почему команда не запускалась. */
  refusal: readonly string[] | null;
}

/** Экран одного сервера. Объект каждый раз новый. */
export interface CommandsState {
  /** Команды; `null` до первого удачного чтения. */
  list: readonly SavedCommand[] | null;
  /** Ошибка последнего чтения как есть; `null`, если оно удалось. */
  error: unknown;
  query: string;
  selected: string | null;
  notice: Notice | null;
  /** Последний запуск каждой команды по её идентификатору. */
  runs: ReadonlyMap<string, Run>;
}

const empty: CommandsState = { list: null, error: null, query: "", selected: null, notice: null, runs: new Map() };

export const useCommands = defineStore("commands", () => {
  const states = shallowRef<ReadonlyMap<string, CommandsState>>(new Map());

  /** Состояние экрана сервера. */
  function stateOf(serverId: string): CommandsState {
    return states.value.get(serverId) ?? empty;
  }

  /** Записывает часть состояния сервера. */
  function patch(serverId: string, change: Partial<CommandsState>): void {
    states.value = new Map(states.value).set(serverId, { ...stateOf(serverId), ...change });
  }

  /** Читает команды сервера. Ошибку не бросает: она записывается рядом с прежним списком. */
  async function load(serverId: string): Promise<void> {
    try {
      patch(serverId, { list: await listCommands(serverId), error: null });
    } catch (error) {
      patch(serverId, { error });
    }
  }

  /** Меняет то, что решает пользователь экрана. */
  function show(serverId: string, change: Partial<Pick<CommandsState, "query" | "selected" | "notice">>): void {
    patch(serverId, change);
  }

  /** Запоминает новый запуск вместо прежнего. */
  function begin(serverId: string, commandId: string, run: Pick<Run, "id" | "command" | "asRoot">): void {
    const fresh: Run = { ...run, startedAt: Date.now(), finishedAt: null, live: noText, output: null, dropped: 0, outcome: null, refusal: null };
    patch(serverId, { runs: new Map(stateOf(serverId).runs).set(commandId, fresh) });
  }

  /**
   * Меняет запуск, если он всё ещё последний у своей команды: сеанс мог
   * закрыться, а команду могли запустить снова.
   */
  function change(serverId: string, commandId: string, id: string, next: Partial<Run>): void {
    const { runs } = stateOf(serverId);
    const run = runs.get(commandId);
    if (run?.id === id) patch(serverId, { runs: new Map(runs).set(commandId, { ...run, ...next }) });
  }

  /** Записывает исход. Итоговый вывод полнее того, что пришёл событиями, и заменяет его. */
  function finish(serverId: string, commandId: string, id: string, { outcome, output, dropped }: { outcome: CommandOutcome; output: string; dropped: number }): void {
    change(serverId, commandId, id, { outcome, output: plainText(output), dropped, live: noText, finishedAt: Date.now() });
  }

  /** Записывает, почему команда не запускалась. */
  function refuse(serverId: string, commandId: string, id: string, refusal: readonly string[]): void {
    change(serverId, commandId, id, { refusal, finishedAt: Date.now() });
  }

  /** Убирает запуск, которого не было: операцию сняли с очереди. */
  function withdraw(serverId: string, commandId: string, id: string): void {
    const runs = new Map(stateOf(serverId).runs);
    if (runs.get(commandId)?.id === id && runs.delete(commandId)) patch(serverId, { runs });
  }

  /** Дописывает вывод к запуску. Опоздавшее событие законченный запуск не меняет. */
  function hear({ operationId, text, skipped }: CommandOutput): void {
    for (const [serverId, { runs }] of states.value) {
      for (const [commandId, run] of runs) {
        if (run.id !== operationId) continue;
        if (run.finishedAt === null) change(serverId, commandId, operationId, { live: addText(run.live, text, skipped > 0) });
        return;
      }
    }
  }

  /** Начинает слушать вывод. Вызывается один раз при запуске приложения. */
  async function watch(): Promise<void> {
    await onCommandOutput(hear);
  }

  // Сеанс закрыт: всё о сервере стирается. Итог идущей команды останется в списке операций.
  follow(
    () => [...states.value.keys()].filter(isConnected),
    (connected, before) => {
      const closed = before.filter((serverId) => !connected.includes(serverId));
      if (closed.length) states.value = new Map([...states.value].filter(([serverId]) => !closed.includes(serverId)));
    },
    { flush: "sync" },
  );

  return { stateOf, load, show, begin, finish, refuse, withdraw, hear, watch };
});
