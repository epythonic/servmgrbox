/**
 * Изменения пакетов: план с сервера, согласие с ним, одно выполнение и исход
 * словами. Сервер и изменение запоминаются в момент нажатия: что бы ни открыли
 * потом, действие относится к ним.
 */
import type { ListsRefresh, PackageChange, PackageOutcome, PackagePlan } from "@/shared/api/models";
import { runOperation } from "@/shared/api/operations";
import { endSessionAfter } from "@/shared/api/sessions";
import { i18n } from "@/shared/i18n";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { describePackageFailure, isPackageFailure } from "@/shared/lib/package-failure";
import { changeName, changeTitle, outcomeNotice } from "./packages";
import { usePackages, type PlannedChange } from "./store";

/** Абзацы объяснения ошибки: причина по коду и ответ сервера как есть. */
export function failureLines(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describePackageFailure(error);
  if (!failure.coded) return [failure.detail];
  return [t(failure.key, failure.params), ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : [])];
}

/** Занято ли само приложение: идёт изменение, составляется план или ждут исхода. */
function isWorking(serverId: string): boolean {
  const { acting, planning, awaited } = usePackages().stateOf(serverId);
  return acting || planning || awaited !== null;
}

/** Занят ли экран: работает приложение или менеджер на сервере. */
export function isOccupied(serverId: string): boolean {
  return isWorking(serverId) || usePackages().stateOf(serverId).packages?.work.status === "busy";
}

/**
 * Просит у сервера план и открывает вопрос. `changed` — прежний план устарел.
 * Отказ показывается на экране: спрашивать тогда не о чем.
 */
export async function askChange(serverId: string, change: PackageChange, changed = false): Promise<void> {
  if (!isOccupied(serverId)) await askPlan(serverId, change, changed);
}

/**
 * Спрашивает об изменении, о котором просил другой раздел. Экран только открыт,
 * и показанная занятость сервера могла остаться с прошлого раза, поэтому о ней
 * говорит сам сервер. Просьба не пропадает молча: занятое приложение отвечает
 * сообщением.
 */
export async function askProposed(serverId: string): Promise<void> {
  const store = usePackages();
  const change = store.takeProposed(serverId);
  if (!change) return;
  if (isWorking(serverId)) store.setNotice(serverId, { text: [i18n.global.t("packages.proposedLater", { change: changeTitle(change) })], failed: true });
  else await askPlan(serverId, change, false);
}

/** Составляет план и открывает вопрос; занятость проверил вызвавший. */
async function askPlan(serverId: string, change: PackageChange, changed: boolean): Promise<void> {
  const store = usePackages();
  store.setNotice(serverId, null);
  store.setProgress(serverId, { planning: true });
  try {
    const plan = await runOperation<PackagePlan>("plan_package_change", { serverId, change }, { slot: `packages-plan:${serverId}`, subject: changeName(change) || undefined });
    // Пока план составлялся, с экрана могли уйти.
    if (store.isWatched(serverId)) store.setProgress(serverId, { question: { change, plan, changed } });
  } catch (error) {
    if (!(error instanceof OperationCancelledError)) store.setNotice(serverId, { text: failureLines(error), failed: true });
    // Отказ часто значит, что показанное устарело.
    void store.refresh(serverId);
  } finally {
    store.setProgress(serverId, { planning: false });
  }
}

/** Закрывает вопрос, ничего не меняя. */
export function declineChange(serverId: string): void {
  usePackages().setProgress(serverId, { question: null });
}

/** Сообщает исход; работу, которая ещё идёт, оставляет ждать следующего чтения. */
async function settle(serverId: string, planned: PlannedChange, outcome: PackageOutcome): Promise<void> {
  const store = usePackages();
  const continues = outcome.status === "continues";
  const manager = store.stateOf(serverId).packages?.manager ?? null;
  store.setProgress(serverId, { awaited: continues ? planned : null });
  await store.refresh(serverId);
  // О продолжающейся работе говорит полоса экрана; ушедшему с него — список операций.
  if (!continues || !store.isWatched(serverId)) store.tell(serverId, outcomeNotice(planned.change, planned.plan, outcome, manager));
}

/**
 * Выполняет изменение, с планом которого согласились. Если план на сервере
 * успел измениться, ничего не сделано, и вопрос задаётся о новом.
 */
export async function acceptChange(serverId: string): Promise<void> {
  const store = usePackages();
  const { question, acting } = store.stateOf(serverId);
  // Занят ли менеджер, скажет сервер: показанное могло устареть.
  if (!question || acting) return;
  const { change, plan } = question;
  store.setProgress(serverId, { question: null, acting: true });
  let replan = false;
  try {
    const outcome = await runOperation<PackageOutcome>("run_package_change", { serverId, change, lines: plan.lines }, { subject: changeName(change) || undefined });
    await settle(serverId, { change, plan }, outcome);
  } catch (error) {
    if (error instanceof OperationCancelledError) {
      // Бэкенд знает, началось ли изменение, поэтому «отменено» значит «ничего не изменено».
      store.setNotice(serverId, { text: [i18n.global.t("packages.outcome.cancelled", { change: changeTitle(change) })], failed: false });
    } else {
      replan = isPackageFailure(error) && error.reason === "changed" && store.isWatched(serverId);
      if (!replan) store.setNotice(serverId, { text: failureLines(error), failed: true });
    }
    await store.refresh(serverId);
  } finally {
    store.setProgress(serverId, { acting: false });
  }
  if (replan) await askChange(serverId, change, true);
}

/**
 * Узнаёт исход изменения, которого приложение не дождалось. Пока сервер занят,
 * спрашивать рано. Вызывается после каждого чтения.
 */
export async function followAwaited(serverId: string): Promise<void> {
  const store = usePackages();
  const { awaited, packages, error } = store.stateOf(serverId);
  if (!awaited || error || !packages || packages.work.status === "busy") return;
  try {
    const outcome = await runOperation<PackageOutcome>("check_package_change", { serverId, change: awaited.change, plan: awaited.plan }, { slot: `packages-check:${serverId}`, background: true });
    if (store.stateOf(serverId).awaited === awaited && outcome.status !== "continues") await settle(serverId, awaited, outcome);
  } catch (failure) {
    // Не вышло сейчас — спросит следующее чтение.
    endSessionAfter(serverId, failure);
  }
}

/** Обновляет на сервере списки репозиториев. */
export async function refreshLists(serverId: string): Promise<void> {
  const store = usePackages();
  if (isOccupied(serverId)) return;
  const { t } = i18n.global;
  store.setNotice(serverId, null);
  store.setProgress(serverId, { acting: true });
  try {
    const { complete, detail } = await runOperation<ListsRefresh>("refresh_package_lists", { serverId });
    store.tell(serverId, {
      failed: !complete,
      text: complete ? [t("packages.outcome.refreshed")] : [t("packages.outcome.refreshedPartly"), ...(detail ? [`${t("operations.serverMessage")}: ${detail}`] : [])],
    });
  } catch (error) {
    if (!(error instanceof OperationCancelledError)) store.setNotice(serverId, { text: failureLines(error), failed: true });
    else if (error.outcome === "interrupted") store.setNotice(serverId, { text: [t("packages.outcome.refreshInterrupted")], failed: false });
  } finally {
    store.setProgress(serverId, { acting: false });
  }
  await store.refresh(serverId);
}
