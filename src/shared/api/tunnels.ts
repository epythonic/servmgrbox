/**
 * Туннели: сохранённые описания, запуск и остановка, событие о перемене
 * состояния. Описания лежат на этом компьютере, поэтому операцией считается
 * только запуск: он входит на сервер.
 */
import { listen } from "@tauri-apps/api/event";
import type { TunnelConfig, TunnelInput, TunnelReport } from "./models";
import { runLocal, runOperation } from "./operations";

/** Сохранённые туннели сервера. */
export function listTunnels(serverId: string): Promise<TunnelConfig[]> {
  return runLocal("get_tunnels", { serverId });
}

/** Состояния туннелей сервера. */
export function readTunnelStates(serverId: string): Promise<TunnelReport[]> {
  return runLocal("get_tunnel_states", { serverId });
}

/** Проверяет и сохраняет туннель. Работающий продолжает работать по-старому, пока его не запустят снова. */
export function saveTunnel(input: TunnelInput): Promise<TunnelConfig> {
  return runLocal("save_tunnel", { input });
}

/** Останавливает и удаляет туннель. */
export function deleteTunnel(id: string): Promise<void> {
  return runLocal("delete_tunnel", { id });
}

/** Запускает туннель заново; отвечает, когда им можно пользоваться или стало ясно, что нельзя. */
export function startTunnel({ id, serverId, name }: TunnelConfig): Promise<TunnelReport> {
  return runOperation("start_tunnel", { serverId, id }, { slot: `tunnel:${id}`, subject: name });
}

/** Останавливает туннель; отвечает, когда порт свободен. */
export function stopTunnel(id: string): Promise<void> {
  return runLocal("stop_tunnel", { id });
}

/** Сообщает о каждой перемене состояния любого туннеля. */
export async function onTunnelChanged(handler: (report: TunnelReport) => void): Promise<void> {
  await listen<TunnelReport>("tunnel-changed", ({ payload }) => { handler(payload); });
}
