/**
 * Изменения файрвола: вопрос, одно выполнение на сервере и итог словами.
 * Сервер и правило запоминаются в момент нажатия: что бы ни открыли потом,
 * действие относится к ним.
 */
import type { FirewallActionResult, FirewallEnablePlan, FirewallRule, FirewallRuleCheck, FirewallRuleResult, NewFirewallRule } from "@/shared/api/models";
import { runLocal, runOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { useAgentLogins } from "@/shared/lib/agent-logins";
import { failureParagraphs } from "@/shared/lib/connection-failure";
import { describeFirewallFailure } from "@/shared/lib/firewall-failure";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { confirmAction, type ConfirmRequest } from "@/shared/ui/confirm";
import { dangerOf, denySshQuestion, disableQuestion, enableQuestion, isRemovalChecked, powerNotice, removalQuestion, ruleNotice, targetText } from "./rules";
import { knownFirewall, useFirewall } from "./store";

/** Чем кончилось добавление. `declined` — пользователь отказался запрещать порт SSH. */
export type AddOutcome = FirewallRuleResult | { status: "cancelled" } | { status: "declined" } | { status: "failed"; error: unknown };

/** Абзацы объяснения ошибки: причина по коду и ответ сервера как есть. */
export function failureLines(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeFirewallFailure(error);
  if (!failure.coded) return failureParagraphs(error);
  return [t(failure.key, failure.params), ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : [])];
}

/** Вопрос об изменении, которое проверят новые входы: агент может попросить подтверждение. */
function checked(serverId: string, question: ConfirmRequest): ConfirmRequest {
  return { ...question, text: [...question.text, ...useAgentLogins().checkWarning(serverId)] };
}

/** Проверяет правило до отправки. Команда местная: к серверу она не обращается. */
export function checkRule(rule: NewFirewallRule): Promise<FirewallRuleCheck> {
  return runLocal<FirewallRuleCheck>("check_firewall_rule", { rule });
}

/** Итоги, после которых в форме делать больше нечего: о них говорит экран. */
export function isSettled({ status }: AddOutcome): boolean {
  return status === "done" || status === "alreadyPresent" || status === "runtimeOnly" || status === "unread";
}

/** Отправляет правило; на запрет порта SSH сначала спрашивает согласие. */
async function sendRule(serverId: string, rule: NewFirewallRule, enabled: boolean): Promise<AddOutcome> {
  const store = useFirewall();
  const send = (acceptSshRisk: boolean): Promise<FirewallRuleResult> =>
    runOperation<FirewallRuleResult>("add_firewall_rule", { serverId, rule, acceptSshRisk }, { subject: `${String(rule.port)}/${rule.protocol}` });
  try {
    const answer = await send(false);
    // С экрана ушли: вопрос о порте одного сервера не задаётся поверх другого.
    if (answer.status !== "needsConsent" || !store.isWatched(serverId)) return answer;
    const question = denySshQuestion(answer.sshPort, enabled);
    return await confirmAction(enabled ? checked(serverId, question) : question) ? await send(true) : { status: "declined" };
  } catch (error) {
    // Бэкенд знает, началось ли изменение, поэтому «отменено» значит «ничего не изменено».
    return error instanceof OperationCancelledError ? { status: "cancelled" } : { status: "failed", error };
  }
}

/**
 * Добавляет правило один раз. Ошибку не бросает: решать, что с введённым делать
 * дальше, должна форма. К возвращению правила уже перечитаны, а строка
 * добавленного или найденного правила выбрана.
 */
export async function addRule(serverId: string, rule: NewFirewallRule): Promise<AddOutcome> {
  const store = useFirewall();
  const before = knownFirewall(store.stateOf(serverId))?.enabled ?? false;
  store.setNotice(serverId, null);
  store.setActing(serverId, true);
  const outcome = await sendRule(serverId, rule, before);
  store.setActing(serverId, false);
  await store.refresh(serverId);
  const now = knownFirewall(store.stateOf(serverId));
  if ("id" in outcome && outcome.id !== null) {
    const { id } = outcome;
    // Поиск мог спрятать строку, о которой сказано «она выбрана».
    store.search(serverId, "");
    if (now?.rules.some((known) => known.id === id)) store.select(serverId, id);
  }
  const worded = outcome.status !== "cancelled" && outcome.status !== "declined" && outcome.status !== "failed";
  // Об остальных итогах говорит форма, но только пока она на странице.
  if (worded && (isSettled(outcome) || !store.isWatched(serverId))) store.tell(serverId, ruleNotice(outcome, "add", now?.enabled ?? before));
  return outcome;
}

/**
 * Удаляет правило после вопроса; отказ ничего не отправляет. Если на сервере
 * оказалось, что без правила порт SSH закроется, бэкенд ничего не меняет, и
 * вопрос задаётся заново с этими словами.
 */
export async function removeRule(serverId: string, rule: FirewallRule): Promise<void> {
  const store = useFirewall();
  const shown = knownFirewall(store.stateOf(serverId));
  if (!shown || store.stateOf(serverId).acting) return;
  let firewall = shown;
  let danger = dangerOf(rule, firewall);
  let sent = false;
  for (;;) {
    const question = removalQuestion(rule, firewall, danger);
    if (!(await confirmAction(isRemovalChecked(rule, firewall) ? checked(serverId, question) : question))) break;
    sent = true;
    store.setActing(serverId, true);
    store.setNotice(serverId, null);
    try {
      const result = await runOperation<FirewallRuleResult>("remove_firewall_rule", { serverId, id: rule.id, acceptSshRisk: danger !== "none" }, { subject: targetText(rule) });
      // Вопрос задаётся по свежему списку: прежний и был неверным.
      await store.refresh(serverId);
      firewall = knownFirewall(store.stateOf(serverId)) ?? firewall;
      if (result.status === "needsConsent" && danger === "none" && store.isWatched(serverId)) {
        // Если и свежий список опасности не показывает, верить надо серверу.
        const seen = dangerOf(rule, firewall);
        danger = seen === "none" ? "ssh" : seen;
        continue;
      }
      store.tell(serverId, ruleNotice(result, "remove", firewall.enabled));
      return;
    } catch (error) {
      if (!(error instanceof OperationCancelledError)) store.setNotice(serverId, { text: failureLines(error), failed: true });
    } finally {
      store.setActing(serverId, false);
    }
    break;
  }
  // После отказа сервера список на экране может быть устаревшим.
  if (sent) await store.refresh(serverId);
}

/** Выполняет включение или выключение и сообщает итог; отказ показывает причиной. */
async function switchPower(serverId: string, change: "enable" | "disable", args: Record<string, unknown>): Promise<void> {
  const store = useFirewall();
  const result = await runOperation<FirewallActionResult>(change === "enable" ? "enable_firewall" : "disable_firewall", { serverId, ...args });
  await store.refresh(serverId);
  store.tell(serverId, powerNotice(result, change));
}

/** Держит экран занятым, пока идёт действие с питанием файрвола, и показывает отказ. */
async function whileActing(serverId: string, act: () => Promise<void>): Promise<void> {
  const store = useFirewall();
  if (store.stateOf(serverId).acting) return;
  store.setActing(serverId, true);
  store.setNotice(serverId, null);
  try {
    await act();
  } catch (error) {
    if (!(error instanceof OperationCancelledError)) store.setNotice(serverId, { text: failureLines(error), failed: true });
    await store.refresh(serverId);
  } finally {
    store.setActing(serverId, false);
  }
}

/** Включает файрвол: план с сервера, вопрос по нему и включение с тем портом SSH, который был в вопросе. */
export async function enableFirewall(serverId: string): Promise<void> {
  await whileActing(serverId, async () => {
    const plan = await runOperation<FirewallEnablePlan>("firewall_enable_plan", { serverId }, { slot: `firewall-plan:${serverId}` });
    // Пока план читался, с экрана могли уйти.
    if (!useFirewall().isWatched(serverId) || !(await confirmAction(checked(serverId, enableQuestion(plan))))) return;
    await switchPower(serverId, "enable", { expectedSshPort: plan.sshPort });
  });
}

/** Выключает файрвол после вопроса. */
export async function disableFirewall(serverId: string): Promise<void> {
  const firewall = knownFirewall(useFirewall().stateOf(serverId));
  if (!firewall) return;
  await whileActing(serverId, async () => {
    if (await confirmAction(disableQuestion(firewall.provider))) await switchPower(serverId, "disable", {});
  });
}
