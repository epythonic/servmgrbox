/**
 * Изменения учётных записей и групп: вопрос, одно выполнение на сервере и итог
 * словами. Сервер и запись запоминаются в момент нажатия: что бы ни открыли
 * потом, действие относится к ним.
 */
import type { AccountGroup, AccountLogin, AccountOutcome, AccountReason, AccountRemovalPlan, AccountUser, NewAccount } from "@/shared/api/models";
import { runLocal, runOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { describeAccountFailure, isAccountFailure } from "@/shared/lib/account-failure";
import { failureParagraphs } from "@/shared/lib/connection-failure";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { confirmAction } from "@/shared/ui/confirm";
import { consentQuestion, groupRemovalQuestion, lockQuestion, outcomeNotice, type AccountTab, type DoneWord } from "./accounts";
import { useAccounts } from "./store";

/** Изменение не сделано. `declined` — пользователь не дал согласия, `busy` — ещё идёт другое. */
type Unfinished = { status: "cancelled" } | { status: "declined" } | { status: "busy" } | { status: "failed"; error: unknown };
/** Чем кончилось изменение. */
export type ChangeResult = AccountOutcome | Unfinished;

/** Изменение, которое уходит на сервер. */
interface Change {
  command: string;
  args: Record<string, unknown>;
  /** Запись, о которой речь: её имя стоит в операции и в итоге. */
  name: string;
  done: DoneWord;
  /** Аргумент, которым передаётся согласие, если бэкенд его попросит. */
  consent?: string;
}

/** Абзацы объяснения ошибки: причина по коду и ответ сервера как есть. */
export function failureLines(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeAccountFailure(error);
  if (!failure.coded) return failureParagraphs(error);
  return [t(failure.key, failure.params), ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : [])];
}

/** Причина отказа, если её назначил бэкенд. */
export function reasonOf(error: unknown): AccountReason | null {
  return isAccountFailure(error) ? error.reason : null;
}

/** Осталась ли в форме работа: изменение не сделано, и введённое ещё пригодится. */
export function isUnfinished(result: ChangeResult): result is Unfinished {
  return ["failed", "cancelled", "declined", "busy"].includes(result.status);
}

/** Отправляет изменение; если бэкенд просит согласия, спрашивает и отправляет снова. */
async function send(serverId: string, { command, args, name, consent }: Change): Promise<ChangeResult> {
  const run = (agreed: boolean): Promise<AccountOutcome> =>
    runOperation<AccountOutcome>(command, { serverId, ...args, ...(consent && { [consent]: agreed }) }, { subject: name });
  try {
    const outcome = await run(false);
    const question = consentQuestion(outcome, name);
    // С экрана ушли: вопрос о записи одного сервера не задаётся поверх другого.
    if (!question || !useAccounts().isWatched(serverId)) return outcome;
    return await confirmAction(question) ? await run(true) : { status: "declined" };
  } catch (error) {
    // Бэкенд знает, началось ли изменение, поэтому «отменено» значит «ничего не изменено».
    return error instanceof OperationCancelledError ? { status: "cancelled" } : { status: "failed", error };
  }
}

/**
 * Выполняет изменение один раз и сообщает итог. Ошибку не бросает: решать, что
 * с введённым делать дальше, должна форма. К возвращению записи уже
 * перечитаны.
 */
async function perform(serverId: string, change: Change): Promise<ChangeResult> {
  const store = useAccounts();
  if (store.stateOf(serverId).acting) return { status: "busy" };
  store.setNotice(serverId, null);
  store.setActing(serverId, true);
  const result = await send(serverId, change);
  store.setActing(serverId, false);
  // И после отказа: список на экране мог устареть.
  if (result.status !== "cancelled" && result.status !== "declined") await store.refresh(serverId, !isUnfinished(result));
  if (!isUnfinished(result)) store.tell(serverId, outcomeNotice(result, change.done, change.name));
  return result;
}

/** То же для кнопки без формы: отказ показывает сам экран. */
async function performAlone(serverId: string, change: Change): Promise<void> {
  const result = await perform(serverId, change);
  if (result.status === "failed") useAccounts().setNotice(serverId, { text: failureLines(result.error), failed: true });
}

/** Показывает созданную запись: поиск и отбор могли её спрятать. */
function reveal(serverId: string, tab: AccountTab, name: string): void {
  const store = useAccounts();
  const { list, filter } = store.stateOf(serverId);
  const record = (tab === "users" ? list?.users : list?.groups)?.find((item) => item.name === name);
  if (!record) return;
  store.show(serverId, { tab, query: "", filter: filter === "system" ? "all" : filter });
  store.select(serverId, tab, name);
}

/** Проверяет поля нового пользователя. Команда местная: к серверу она не обращается. */
export function checkNew(input: NewAccount): Promise<void> {
  return runLocal<undefined>("check_new_account", { input });
}

/** Создаёт пользователя. */
export async function createUser(serverId: string, input: NewAccount): Promise<ChangeResult> {
  const result = await perform(serverId, { command: "create_account", args: { input }, name: input.name, done: input.password === null ? "createdKey" : "created" });
  if (!isUnfinished(result)) reveal(serverId, "users", input.name);
  return result;
}

/** Меняет дополнительные группы пользователя, если на сервере они ещё прежние. */
export function changeGroups(serverId: string, user: AccountUser, groups: readonly string[]): Promise<ChangeResult> {
  return perform(serverId, { command: "change_account_groups", args: { name: user.name, expected: user.supplementaryGroups, groups }, name: user.name, done: "groups", consent: "acceptAdminLoss" });
}

/** Меняет пароль. Своя запись узнаётся по имени: root защищён как root, даже если подключён он. */
export function changePassword(serverId: string, user: AccountUser, password: string): Promise<ChangeResult> {
  const own = useAccounts().stateOf(serverId).list?.active === user.name;
  return perform(serverId, { command: "set_account_password", args: { name: user.name, uid: user.uid, password }, name: user.name, done: own ? "ownPassword" : "password", consent: "acceptOwnPassword" });
}

/** Меняет оболочку, если на сервере она ещё прежняя. */
export function changeShell(serverId: string, user: AccountUser, shell: string): Promise<ChangeResult> {
  return perform(serverId, { command: "set_account_shell", args: { name: user.name, uid: user.uid, expected: user.shell, shell }, name: user.name, done: "shell" });
}

/** Блокирует пользователя после вопроса. */
export async function lockUser(serverId: string, user: AccountUser, login: AccountLogin | null): Promise<void> {
  if (!(await confirmAction(lockQuestion(user, login)))) return;
  await performAlone(serverId, { command: "set_account_lock", args: { name: user.name, uid: user.uid, locked: true }, name: user.name, done: "locked" });
}

/** Возвращает пользователю вход. Вопроса нет: ничьих данных и доступа это не отнимает. */
export function unlockUser(serverId: string, user: AccountUser): Promise<void> {
  return performAlone(serverId, { command: "set_account_lock", args: { name: user.name, uid: user.uid, locked: false }, name: user.name, done: "unlocked" });
}

/**
 * Узнаёт, что удалится вместе с пользователем. `null` — спрашивать не о чем:
 * сервер отказал, и причина уже на экране, либо с экрана ушли.
 */
export async function planRemoval(serverId: string, user: AccountUser): Promise<AccountRemovalPlan | null> {
  const store = useAccounts();
  if (store.stateOf(serverId).acting) return null;
  store.setNotice(serverId, null);
  store.setActing(serverId, true);
  try {
    const plan = await runOperation<AccountRemovalPlan>("plan_account_removal", { serverId, name: user.name }, { slot: `account-plan:${serverId}`, subject: user.name });
    return store.isWatched(serverId) ? plan : null;
  } catch (error) {
    if (!(error instanceof OperationCancelledError)) {
      store.setNotice(serverId, { text: failureLines(error), failed: true });
      await store.refresh(serverId, false);
    }
    return null;
  } finally {
    store.setActing(serverId, false);
  }
}

/** Удаляет пользователя по плану; каталог стирает только с `eraseHome`. */
export function removeUser(serverId: string, plan: AccountRemovalPlan, eraseHome: boolean): Promise<ChangeResult> {
  return perform(serverId, { command: "remove_account", args: { name: plan.name, uid: plan.uid, home: plan.home, eraseHome }, name: plan.name, done: "removed" });
}

/** Создаёт группу. */
export async function createGroup(serverId: string, name: string): Promise<ChangeResult> {
  const result = await perform(serverId, { command: "create_account_group", args: { name }, name, done: "groupCreated" });
  if (!isUnfinished(result)) reveal(serverId, "groups", name);
  return result;
}

/** Удаляет группу после вопроса. */
export async function removeGroup(serverId: string, group: AccountGroup): Promise<void> {
  if (!(await confirmAction(groupRemovalQuestion(group)))) return;
  await performAlone(serverId, { command: "delete_account_group", args: { name: group.name, gid: group.gid }, name: group.name, done: "groupRemoved" });
}
