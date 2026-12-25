/**
 * Действия с туннелями: сохранение, запуск, остановка и удаление. Каждое
 * кончается чтением списка или состоянием от бэкенда; ошибка становится
 * сообщением на экране своего сервера.
 */
import type { TunnelConfig, TunnelInput } from "@/shared/api/models";
import { deleteTunnel, saveTunnel, startTunnel, stopTunnel } from "@/shared/api/tunnels";
import { i18n } from "@/shared/i18n";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { describeTunnelError } from "@/shared/lib/tunnel-failure";
import { confirmAction } from "@/shared/ui/confirm";
import { useTunnels } from "./store";
import { isActive, isLoopback } from "./tunnels";

/** Показывает ошибку на экране сервера. Отмена и отказ на вопрос — не ошибка. */
function complain(serverId: string, error: unknown): void {
  if (error instanceof OperationCancelledError) return;
  const { title, detail } = describeTunnelError(error);
  useTunnels().show(serverId, { notice: { failed: true, text: detail ? [title, detail] : [title] } });
}

/** Запускает туннель; работающий запускается заново. Почему не вышло, скажет его состояние. */
export async function start(tunnel: TunnelConfig): Promise<void> {
  const store = useTunnels();
  store.show(tunnel.serverId, { notice: null });
  try {
    store.apply(await startTunnel(tunnel));
  } catch (error) {
    complain(tunnel.serverId, error);
  }
}

/** Кладёт адрес туннеля в буфер обмена; `false`, если система не дала. */
export async function copyAddress(serverId: string, address: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(address);
    return true;
  } catch (error) {
    complain(serverId, error);
    return false;
  }
}

/** Останавливает туннель и ждёт, пока освободится порт. */
export async function stop({ id, serverId }: TunnelConfig): Promise<void> {
  const store = useTunnels();
  if (store.busy.has(id)) return;
  store.show(serverId, { notice: null });
  store.setBusy(id, true);
  try {
    await stopTunnel(id);
  } catch (error) {
    complain(serverId, error);
  } finally {
    store.setBusy(id, false);
  }
}

/** Удаляет туннель после согласия; работающий останавливается. */
export async function remove(tunnel: TunnelConfig): Promise<void> {
  const { t } = i18n.global;
  const store = useTunnels();
  const { id, serverId, name } = tunnel;
  if (store.busy.has(id)) return;
  const agreed = await confirmAction({
    title: t("tunnels.confirm.removeTitle", { name }),
    text: [t(isActive(store.tunnelState(id)) ? "tunnels.confirm.removeActive" : "tunnels.confirm.removeText")],
    confirmLabel: t("tunnels.confirm.remove"),
    cancelLabel: t("tunnels.confirm.keep"),
  });
  if (!agreed || store.busy.has(id)) return;
  store.setBusy(id, true);
  try {
    await deleteTunnel(id);
    store.forget(id);
    if (store.stateOf(serverId).selected === id) store.show(serverId, { selected: null });
  } catch (error) {
    complain(serverId, error);
  } finally {
    store.setBusy(id, false);
  }
  await store.load(serverId);
}

/** Спрашивает согласия, если портом туннеля смогут пользоваться другие компьютеры. */
async function agreeToOpen({ kind, bindHost, bindPort }: TunnelInput): Promise<boolean> {
  // Прокси на открытом адресе бэкенд не сохранит, спрашивать не о чем.
  if (kind === "socks" || !bindHost.trim() || isLoopback(bindHost)) return true;
  const { t } = i18n.global;
  return confirmAction({
    title: t("tunnels.confirm.openTitle", { port: String(bindPort) }),
    text: [t(kind === "remote" ? "tunnels.confirm.openRemote" : "tunnels.confirm.openLocal", { host: bindHost.trim() })],
    confirmLabel: t("tunnels.confirm.open"),
    cancelLabel: t("tunnels.confirm.fix"),
    danger: true,
  });
}

/**
 * Сохраняет туннель и, если просили или он уже работает, запускает его.
 * Отказ бросает: форма остаётся открытой и показывает его у поля. `false` —
 * пользователь не согласился открыть порт другим.
 */
export async function save(input: TunnelInput, andStart: boolean): Promise<boolean> {
  if (!await agreeToOpen(input)) return false;
  const store = useTunnels();
  const tunnel = await saveTunnel(input);
  await store.load(input.serverId);
  store.show(input.serverId, { selected: tunnel.id, query: "", notice: null });
  // Вход на сервер может быть долгим, и форма его не ждёт: ход видно в списке.
  if (andStart || isActive(store.tunnelState(tunnel.id))) void start(tunnel);
  return true;
}
