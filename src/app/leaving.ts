/**
 * Что оборвётся, если закрыть соединения серверов: действия и передачи, туннели,
 * программы в терминалах. Один вопрос на всё, сколько бы серверов ни затронуло.
 */
import { useServers } from "@/features/servers/store";
import { useTunnels } from "@/features/tunnels/store";
import { workOf } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { isRemoteCommand, type Operation } from "@/shared/lib/operation-queue";
import { confirmAction } from "@/shared/ui/confirm";
import { useDock } from "./dock";

/** Что пользователь потеряет. */
export interface Losses {
  /** Абзацы вопроса; пусто, если терять нечего. */
  text: string[];
  /** Есть незаконченная работа, а не одни туннели. */
  unfinished: boolean;
}

/** Собирает, что оборвётся на этих серверах. Если их несколько, у каждого имени стоит сервер. */
export async function lossesOf(serverIds: readonly string[]): Promise<Losses> {
  const { t } = i18n.global;
  // Ответ терминалов идёт до двух секунд, и за это время могли начать новое
  // действие: остальное смотрят после него.
  const programs = await useDock().losses(({ serverId }) => serverIds.includes(serverId));
  const work = serverIds.flatMap((serverId) => workOf(serverId));
  const named = (serverId: string, name: string): string => (serverIds.length > 1 ? `${name} (${useServers().nameOf(serverId)})` : name);
  const tunnels = serverIds.flatMap((serverId) => useTunnels().activeOf(serverId).map((name) => named(serverId, name)));
  const names = (state: Operation["state"]): string => work
    .filter((operation) => operation.state === state)
    .map(({ command, subject, serverId }) => {
      const name = isRemoteCommand(command) ? t(`operations.names.${command}`) : command;
      return named(serverId ?? "", subject ? `${name} · ${subject}` : name);
    })
    .join(", ");
  const [running, queued] = [names("running"), names("queued")];
  return {
    text: [
      ...(running ? [t("operations.confirmLeave.running", { names: running })] : []),
      ...(queued ? [t("operations.confirmLeave.queued", { names: queued })] : []),
      ...(tunnels.length ? [t("operations.confirmLeave.tunnels", { names: tunnels.join(", ") }, tunnels.length)] : []),
      ...programs,
      ...(work.length ? [t("operations.confirmLeave.text")] : []),
    ],
    unfinished: work.length > 0 || programs.length > 0,
  };
}

/** Спрашивает, можно ли отключиться от сервера. `false` — пользователь остался. */
export async function mayLeave(serverId: string, confirmLabel: string): Promise<boolean> {
  const { t } = i18n.global;
  const { text, unfinished } = await lossesOf([serverId]);
  if (!text.length) return true;
  return confirmAction({
    title: t(unfinished ? "operations.confirmLeave.title" : "operations.confirmLeave.tunnelsTitle", { server: useServers().nameOf(serverId) }),
    text,
    confirmLabel,
    cancelLabel: t("operations.confirmLeave.stay"),
  });
}

/** Спрашивает, можно ли сохранить настройки, из-за которых закроются соединения этих серверов. */
export async function mayChange(serverIds: readonly string[]): Promise<boolean> {
  const { t } = i18n.global;
  const { text } = await lossesOf(serverIds);
  if (!text.length) return true;
  return confirmAction({
    title: t("servers.confirmChange.title"),
    text: [t("servers.confirmChange.text", { names: serverIds.map(useServers().nameOf).join(", ") }, serverIds.length), ...text],
    confirmLabel: t("servers.confirmChange.confirm"),
    cancelLabel: t("servers.confirmChange.stay"),
  });
}
