/**
 * Действия со службами: вопрос перед опасным, одно выполнение на сервере и
 * итог словами. Сервер и служба запоминаются в момент нажатия: что бы ни
 * открыли потом, действие относится к ним.
 */
import type { ServiceAction, ServiceProfile, ServiceUnit } from "@/shared/api/models";
import { runOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { describeServiceFailure, isServiceFailure } from "@/shared/lib/service-failure";
import { confirmAction, type ConfirmRequest } from "@/shared/ui/confirm";
import { useServices } from "./store";

/** Отнимает ли действие доступ к серверу, если выполнить его со службой доступа. */
function cutsAccess(unit: ServiceUnit, action: ServiceAction): boolean {
  return unit.guardsAccess && (action === "stop" || action === "disable");
}

/** Вопрос перед действием; `null`, если действие подтверждения не требует. */
export function questionFor(unit: ServiceUnit, action: ServiceAction): ConfirmRequest | null {
  const { t } = i18n.global;
  const { name } = unit;
  const cancelLabel = t("services.confirm.cancel");
  const confirmLabel = t(`services.actions.${action}`);
  if (cutsAccess(unit, action)) {
    return {
      title: t("services.confirm.accessStopTitle"),
      text: [t(action === "stop" ? "services.confirm.accessStopText" : "services.confirm.accessDisableText", { name }), t("services.confirm.accessReturn")],
      confirmLabel,
      cancelLabel,
      danger: true,
    };
  }
  if (action === "stop") return { title: t("services.confirm.stopTitle"), text: [t("services.confirm.stopText", { name })], confirmLabel, cancelLabel };
  if (action === "disable") return { title: t("services.confirm.disableTitle"), text: [t("services.confirm.disableText", { name })], confirmLabel, cancelLabel };
  if (action === "restart" && unit.guardsAccess) return { title: t("services.confirm.restartTitle"), text: [t("services.confirm.restartText", { name })], confirmLabel, cancelLabel };
  return null;
}

/** Абзацы объяснения ошибки: причина по коду, состояние службы после действия и сообщение systemd как есть. */
export function failureLines(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeServiceFailure(error);
  if (!failure.coded) return [failure.detail];
  const profile = isServiceFailure(error) ? error.profile : null;
  return [
    t(failure.key, failure.params),
    ...(profile ? [t("services.outcome.state", { state: t(`services.active.${profile.unit.active}`) })] : []),
    ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : []),
  ];
}

/**
 * Выполняет действие со службой: спрашивает, если нужно, отправляет один раз
 * и показывает новое состояние. Отказ на вопрос ничего не отправляет. Неудача
 * попадает в список операций сама, а на экран — если сеанс сервера ещё открыт.
 */
export async function runAction(serverId: string, unit: ServiceUnit, action: ServiceAction): Promise<void> {
  const services = useServices();
  if (services.stateOf(serverId).acting.has(unit.name)) return;
  const question = questionFor(unit, action);
  if (question && !(await confirmAction(question))) return;
  services.setActing(serverId, unit.name, true);
  services.setNotice(serverId, null);
  try {
    const profile = await runOperation<ServiceProfile>(
      "run_service_action",
      { serverId, service: unit.name, action, accessLossAccepted: cutsAccess(unit, action) },
      { subject: unit.name },
    );
    services.adopt(serverId, profile);
  } catch (error) {
    if (!(error instanceof OperationCancelledError)) {
      if (isServiceFailure(error) && error.profile) services.adopt(serverId, error.profile);
      services.setNotice(serverId, { text: failureLines(error), failed: true });
    } else if (error.outcome === "interrupted") {
      services.setNotice(serverId, { text: [i18n.global.t("services.outcome.interrupted", { name: unit.name })], failed: false });
    }
  } finally {
    services.setActing(serverId, unit.name, false);
  }
  // Чтение, начатое до действия, вытесняется этим и прежнего состояния не вернёт.
  await services.refresh(serverId);
}
