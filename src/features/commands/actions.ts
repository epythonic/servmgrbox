/**
 * Действия с командами: запуск, остановка, сохранение, удаление и переход в
 * терминал. Ошибка становится сообщением на экране своего сервера или строкой
 * у запуска.
 */
import { deleteCommand, runCommand, saveCommand, terminalCommand } from "@/shared/api/commands";
import type { SavedCommand, SavedCommandInput } from "@/shared/api/models";
import { cancelOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { describeCommandFailure } from "@/shared/lib/command-failure";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import type { SectionTarget } from "@/shared/sections";
import { confirmAction } from "@/shared/ui/confirm";
import { judge } from "./commands";
import { useCommands } from "./store";

/** Абзацы объяснения ошибки: причина по коду и ответ сервера как есть. */
export function failureLines(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeCommandFailure(error);
  if (!failure.coded) return [failure.detail];
  return [t(failure.key), ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : [])];
}

/** Показывает ошибку на экране сервера. Отмена и отказ на вопрос — не ошибка. */
function complain(serverId: string, error: unknown): void {
  if (!(error instanceof OperationCancelledError)) useCommands().show(serverId, { notice: { failed: true, text: failureLines(error) } });
}

/** Выполняется ли команда или ждёт очереди. */
export function isActive(serverId: string, commandId: string): boolean {
  return useCommands().stateOf(serverId).runs.get(commandId)?.finishedAt === null;
}

/** Можно ли запускать: у команды нет отметки «спрашивать» или пользователь согласился. */
async function mayRun(serverName: string, { name, command, asRoot, ask }: SavedCommand): Promise<boolean> {
  if (!ask) return true;
  const { t } = i18n.global;
  return confirmAction({
    title: t("commands.confirm.runTitle", { name, server: serverName }),
    text: [...(asRoot ? [t("commands.confirm.runRoot")] : []), command],
    confirmLabel: t("commands.confirm.run"),
    cancelLabel: t("commands.confirm.cancel"),
  });
}

/** Запускает команду с тем текстом, который показан. Если у неё стоит отметка, сначала спрашивает. */
export async function start(serverId: string, serverName: string, saved: SavedCommand): Promise<void> {
  const { id: commandId, name, command, asRoot } = saved;
  const store = useCommands();
  if (isActive(serverId, commandId) || !(await mayRun(serverName, saved)) || isActive(serverId, commandId)) return;
  const id = crypto.randomUUID();
  store.show(serverId, { notice: null });
  store.begin(serverId, commandId, { id, command, asRoot });
  try {
    store.finish(serverId, commandId, id, await runCommand({ id, serverId, name, command, asRoot, judge: ({ outcome }) => judge(outcome) }));
  } catch (error) {
    // Операцию сняли с очереди, или пользователь отказался отвечать на вопрос: запуска не было.
    if (error instanceof OperationCancelledError) store.withdraw(serverId, commandId, id);
    else store.refuse(serverId, commandId, id, failureLines(error));
  }
}

/** Останавливает команду после согласия; ждущая просто уходит из очереди. */
export async function stop(serverId: string, { id: commandId, name }: SavedCommand, waiting: boolean): Promise<void> {
  const { t } = i18n.global;
  const run = useCommands().stateOf(serverId).runs.get(commandId);
  if (run?.finishedAt !== null) return;
  const agreed = waiting || await confirmAction({
    title: t("commands.confirm.stopTitle", { name }),
    text: [t("commands.confirm.stopText")],
    confirmLabel: t("commands.confirm.stop"),
    cancelLabel: t("commands.confirm.keepRunning"),
  });
  if (agreed) cancelOperation(run.id);
}

/** Сохраняет команду и выбирает её. Отказ бросает: форма показывает его у поля. */
export async function save(serverId: string, input: SavedCommandInput): Promise<void> {
  const store = useCommands();
  const saved = await saveCommand(input);
  await store.load(serverId);
  store.show(serverId, { selected: saved.id, query: "", notice: null });
}

/** Удаляет команду после согласия. */
export async function remove(serverId: string, { id, name, serverId: owner }: SavedCommand): Promise<void> {
  const { t } = i18n.global;
  const store = useCommands();
  const agreed = await confirmAction({
    title: t("commands.confirm.removeTitle", { name }),
    text: [
      t(owner === null ? "commands.confirm.removeEverywhere" : "commands.confirm.removeText"),
      ...(isActive(serverId, id) ? [t("commands.confirm.removeRunning")] : []),
    ],
    confirmLabel: t("commands.confirm.remove"),
    cancelLabel: t("commands.confirm.keep"),
  });
  if (!agreed) return;
  try {
    await deleteCommand(id);
    if (store.stateOf(serverId).selected === id) store.show(serverId, { selected: null });
  } catch (error) {
    complain(serverId, error);
  }
  await store.load(serverId);
}

/**
 * Готовит команду для терминала. Там она запускается сразу, поэтому отметка
 * «спрашивать» действует и здесь. `null` — пользователь отказался или не вышло,
 * и причина уже на экране.
 */
export async function prepareTerminal(serverId: string, serverName: string, saved: SavedCommand): Promise<SectionTarget | null> {
  if (!(await mayRun(serverName, saved))) return null;
  const { name, command, asRoot } = saved;
  try {
    return { kind: "terminal", command: await terminalCommand(command, asRoot), title: name, once: true };
  } catch (error) {
    complain(serverId, error);
    return null;
  }
}
