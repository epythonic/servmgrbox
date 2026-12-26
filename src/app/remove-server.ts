/** Удаление сервера: один вопрос обо всём, что пропадёт, и итог. */
import { useServers } from "@/features/servers/store";
import { reportOutcome } from "@/shared/api/operations";
import { deleteServer, serverDeleteEffect } from "@/shared/api/servers";
import { vaultStatus } from "@/shared/api/vault";
import { i18n } from "@/shared/i18n";
import { describeServerError } from "@/shared/lib/server-failure";
import { confirmAction } from "@/shared/ui/confirm";
import { abandonWork, lossesOf } from "./leaving";
import { useWorkspace } from "./workspace";

/**
 * Спрашивает и удаляет сервер. Вопрос называет тех, кто подключается через него,
 * и работу, которая оборвётся. Сбой попадает в список операций: у удаления нет
 * своего окна, где его показать.
 */
export async function removeServer(serverId: string): Promise<void> {
  const { t } = i18n.global;
  const servers = useServers();
  const server = servers.find(serverId);
  if (!server) return;
  try {
    const [affected, vault] = await Promise.all([serverDeleteEffect(serverId), vaultStatus()]);
    const { text } = await lossesOf(affected);
    const through = servers.list.filter(({ jumpHostId }) => jumpHostId === serverId).map(({ name }) => name);
    const agreed = await confirmAction({
      title: t("servers.confirmDelete.title", { name: server.name }),
      text: [
        t("servers.confirmDelete.text"),
        ...(vault.configured && !vault.unlocked ? [t("servers.confirmDelete.locked")] : []),
        ...(through.length ? [t("servers.confirmDelete.through", { names: through.join(", ") }, through.length)] : []),
        ...text,
      ],
      confirmLabel: t("servers.confirmDelete.confirm"),
      cancelLabel: t("servers.confirmDelete.stay"),
      danger: true,
    });
    if (!agreed) return;
    abandonWork(affected);
    useWorkspace().serverDeleted(serverId, await deleteServer(serverId));
  } catch (error) {
    const { title, detail } = describeServerError(error);
    reportOutcome({ message: [t("servers.failure.delete", { name: server.name }), title, detail].filter(Boolean).join(" "), failed: true });
  }
}
