/**
 * Туннели для показа: слова о состоянии, адреса, поиск и порядок, заготовка
 * новой формы. К бэкенду не обращается.
 */
import type { TunnelConfig, TunnelInput, TunnelKind, TunnelRefusal, TunnelState } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";

/** Виды туннелей в порядке показа в форме. */
export const tunnelKinds: readonly TunnelKind[] = ["local", "socks", "remote"];

/** Цель, к которой попросили проложить туннель из другого раздела. */
export interface TunnelTarget {
  host: string;
  port: number;
}

/** Состояние туннеля, о котором ничего не известно. */
export const stopped: TunnelState = { status: "stopped" };

/** Адрес с портом: IPv6 берётся в скобки. */
export function endpoint(host: string, port: number): string {
  return host.includes(":") ? `[${host}]:${String(port)}` : `${host}:${String(port)}`;
}

/** Адрес приёма туннеля. */
export function bindOf({ bindHost, bindPort }: TunnelConfig): string {
  return endpoint(bindHost, bindPort);
}

/** Куда ведёт туннель; у прокси цель называет программа. */
export function targetOf({ kind, targetHost, targetPort }: TunnelConfig): string {
  return kind === "socks" ? i18n.global.t("tunnels.anyTarget") : endpoint(targetHost, targetPort);
}

/** Путь туннеля одной строкой: «localhost:5432 → db.internal:5432». */
export function routeOf(tunnel: TunnelConfig): string {
  return `${bindOf(tunnel)} → ${targetOf(tunnel)}`;
}

/** Только ли этот компьютер (у обратного — только сервер) сможет подключиться. */
export function isLoopback(host: string): boolean {
  const bare = host.trim().toLowerCase().replace(/^\[(.*)\]$/u, "$1");
  return bare === "localhost" || bare === "::1" || /^127(?:\.\d{1,3}){3}$/u.test(bare);
}

/** Держит ли туннель порт: его правка требует перезапуска, а закрытие вкладки его прервёт. */
export function isActive({ status }: TunnelState): boolean {
  return status === "running" || status === "starting" || status === "reconnecting";
}

/** Что программе указать, чтобы пойти через туннель; `null` у обратного: он ждёт на сервере. */
export function addressToUse({ kind, bindHost, bindPort }: TunnelConfig): string | null {
  if (kind === "remote") return null;
  // «Все адреса» слушать можно, а подключиться к ним нельзя. `localhost` тут не
  // годится: на его втором адресе может ждать чужая служба.
  const everywhere: Record<string, string> = { "0.0.0.0": "127.0.0.1", "::": "::1" };
  const host = everywhere[bindHost] ?? bindHost;
  return kind === "socks" ? `socks5h://${endpoint(host, bindPort)}` : endpoint(host, bindPort);
}

/** Почему соединение не состоялось, словами. */
export function refusalText({ reason, target }: TunnelRefusal): string {
  // Ненайденное имя сервер не отличает от закрытого порта, и причину экран не выдумывает.
  return i18n.global.t(`tunnels.refusal.${reason}`, { target });
}

/** Туннели, подходящие под поиск. Сервер уже отдал их по имени. */
export function visibleTunnels(tunnels: readonly TunnelConfig[], query: string): TunnelConfig[] {
  const needle = query.trim().toLowerCase();
  return tunnels.filter((tunnel) => needle === "" || [tunnel.name, routeOf(tunnel), i18n.global.t(`tunnels.kinds.${tunnel.kind}.name`)].some((text) => text.toLowerCase().includes(needle)));
}

/** Сохранённый туннель, который принимает на том же порту той же стороны. */
export function samePort(tunnels: readonly TunnelConfig[], id: string | null, kind: TunnelKind, port: number): TunnelConfig | null {
  return tunnels.find((other) => other.id !== id && other.bindPort === port && (other.kind === "remote") === (kind === "remote")) ?? null;
}

/**
 * Порт этого компьютера для новой цели: тот же, если он не занят другим
 * туннелем и не из первых 1024 — их система бережёт для служб.
 */
function suggestedPort(tunnels: readonly TunnelConfig[], port: number): number | null {
  const free = (candidate: number): boolean => candidate > 1023 && candidate < 65_536 && !samePort(tunnels, null, "local", candidate);
  return [port, port + 8000].find(free) ?? null;
}

/** Поля формы: числа в ней — текст, каким его набирают. */
export interface TunnelDraft {
  id: string | null;
  kind: TunnelKind;
  name: string;
  bindHost: string;
  bindPort: string;
  targetHost: string;
  targetPort: string;
}

/** Форма нового туннеля; `target` — цель, названная другим разделом. */
export function newDraft(tunnels: readonly TunnelConfig[], target: TunnelTarget | null): TunnelDraft {
  const draft: TunnelDraft = { id: null, kind: "local", name: "", bindHost: "localhost", bindPort: "", targetHost: "", targetPort: "" };
  if (!target) return draft;
  const port = suggestedPort(tunnels, target.port);
  return { ...draft, name: i18n.global.t("tunnels.form.suggestedName", { port: String(target.port) }), bindPort: port === null ? "" : String(port), targetHost: target.host, targetPort: String(target.port) };
}

/** Форма сохранённого туннеля. */
export function draftOf(tunnel: TunnelConfig): TunnelDraft {
  const { id, kind, name, bindHost, bindPort, targetHost, targetPort } = tunnel;
  return { id, kind, name, bindHost, bindPort: String(bindPort), targetHost, targetPort: kind === "socks" ? "" : String(targetPort) };
}

/** Порт из поля; ноль — не порт, и бэкенд назовёт поле. */
export function portNumber(text: string): number {
  return /^\d{1,5}$/u.test(text.trim()) ? Number(text.trim()) : 0;
}

/** Поля формы для бэкенда. */
export function inputOf(serverId: string, draft: TunnelDraft): TunnelInput {
  return { ...draft, serverId, bindPort: portNumber(draft.bindPort), targetPort: portNumber(draft.targetPort) };
}
