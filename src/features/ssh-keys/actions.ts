/**
 * Добавление и удаление SSH-ключей: вопрос перед удалением, одно выполнение на
 * сервере и итог словами. Сервер и ключ запоминаются в момент нажатия: что бы
 * ни открыли потом, действие относится к ним.
 */
import type { AuthorizedKey, KeyAddResult, KeyPreview, KeyRemoveResult } from "@/shared/api/models";
import { runLocal, runOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { describeKeyFailure, isKeyFailure } from "@/shared/lib/key-failure";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { confirmAction } from "@/shared/ui/confirm";
import { dangerOf, keyName, removalQuestion, risksOf } from "./keys";
import { knownSettings, useKeys } from "./store";

/** Чем кончилось добавление. */
export type AddOutcome = KeyAddResult | { status: "cancelled" } | { status: "failed"; error: unknown };

/** Абзацы объяснения ошибки: причина по коду и сообщение сервера как есть. */
export function failureLines(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeKeyFailure(error);
  if (!failure.coded) return [failure.detail];
  return [t(failure.key, failure.params), ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : [])];
}

/** Разбирает введённый ключ. Команда местная: к серверу она не обращается. */
export function inspectKey(text: string): Promise<KeyPreview> {
  return runLocal<KeyPreview>("inspect_public_key", { text });
}

/**
 * Добавляет ключ один раз. Ошибку не бросает: решать, что с введённым делать
 * дальше, должна форма. Список к возвращению уже перечитан, и строка ключа
 * выбрана.
 *
 * Если связь прервалась во время записи, итог узнаётся по списку: ключ с таким
 * отпечатком либо появился, либо нет.
 */
export async function addKey(serverId: string, text: string, preview: KeyPreview): Promise<AddOutcome> {
  const keys = useKeys();
  const { t } = i18n.global;
  keys.setNotice(serverId, null);
  let outcome: AddOutcome;
  try {
    outcome = await runOperation<KeyAddResult>("add_authorized_key", { serverId, key: text.trim() }, { subject: keyName(preview) });
  } catch (error) {
    // Бэкенд знает, началась ли замена, поэтому «отменено» значит «ничего не записано».
    outcome = error instanceof OperationCancelledError ? { status: "cancelled" } : { status: "failed", error };
  }
  const started = Date.now();
  await keys.refresh(serverId);
  if (outcome.status === "failed" && isKeyFailure(outcome.error) && outcome.error.reason === "unknown") {
    const { list, readAt } = keys.stateOf(serverId);
    const landed = readAt !== null && readAt >= started && list?.keys.find((key) => key.fingerprint === preview.fingerprint);
    if (landed) outcome = { status: "done", id: landed.id };
  }
  if (outcome.status === "done" || outcome.status === "alreadyPresent") {
    const { id } = outcome;
    // Поиск мог спрятать строку, о которой сказано «она выбрана».
    keys.search(serverId, "");
    if (keys.stateOf(serverId).list?.keys.some((key) => key.id === id)) keys.select(serverId, id);
  }
  if (outcome.status === "alreadyPresent") keys.tell(serverId, t("keys.outcome.alreadyPresent"), false);
  return outcome;
}

/**
 * Удаляет ключ после вопроса; отказ ничего не отправляет. Если файл на сервере
 * оказался опаснее, чем список на экране, бэкенд ничего не пишет, и вопрос
 * задаётся заново с его словами.
 */
export async function removeKey(serverId: string, key: AuthorizedKey): Promise<void> {
  const keys = useKeys();
  const { t } = i18n.global;
  const { list, acting } = keys.stateOf(serverId);
  if (!list || acting.has(key.id)) return;
  let danger = dangerOf(key, list, knownSettings(keys.stateOf(serverId)));
  let sent = false;
  for (;;) {
    if (!(await confirmAction(removalQuestion(key, keys.stateOf(serverId).list ?? list, danger)))) break;
    sent = true;
    keys.setActing(serverId, key.id, true);
    keys.setNotice(serverId, null);
    try {
      const answer = await runOperation<KeyRemoveResult>("remove_authorized_key", {
        serverId, id: key.id, accepted: risksOf(danger), settings: knownSettings(keys.stateOf(serverId)),
      }, { subject: keyName(key) });
      if (answer.status === "needsConsent" && keys.isWatched(serverId)) {
        danger = { own: answer.own, last: answer.last, doubtful: answer.doubtful, password: answer.password };
        // Вопрос задаётся по свежему списку: прежний и был неверным.
        await keys.refresh(serverId);
        // Пока список читался, с экрана могли уйти.
        if (keys.isWatched(serverId)) continue;
      }
      // Ушли с экрана: вопрос о ключах одного сервера не задаётся поверх другого.
      if (answer.status !== "done") keys.tell(serverId, t(`keys.outcome.${answer.status}`), true);
    } catch (error) {
      if (!(error instanceof OperationCancelledError)) keys.setNotice(serverId, { text: failureLines(error), failed: true });
    } finally {
      keys.setActing(serverId, key.id, false);
    }
    break;
  }
  // Чтение, начатое до действия, вытесняется этим и прежнего состояния не вернёт.
  if (sent) await keys.refresh(serverId);
}
